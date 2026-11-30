use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock};

use image::codecs::gif::GifDecoder;
use image::codecs::webp::WebPDecoder;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageReader};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GENERIC_READ, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_WICPixelFormat32bppPBGRA, IWICBitmapSource, IWICImagingFactory,
    WICBitmapDitherTypeNone, WICBitmapPaletteTypeCustom, WICBitmapTransformFlipHorizontal,
    WICBitmapTransformFlipVertical, WICBitmapTransformOptions, WICBitmapTransformRotate180,
    WICBitmapTransformRotate270, WICBitmapTransformRotate90, WICDecodeMetadataCacheOnDemand,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;

pub const WM_APP_IMAGE_LOADED: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 1;
const MAX_ANIMATED_BYTES: usize = 160 * 1024 * 1024;
const MAX_ANIMATED_FRAMES: usize = 600;
pub const MAX_RASTER_DIMENSION: u32 = 8192;

pub struct ImageFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub delay_ms: u32,
}

pub enum LoadedImage {
    Static {
        width: u32,
        height: u32,
        bgra: Vec<u8>,
    },
    Animated {
        width: u32,
        height: u32,
        frames: Vec<ImageFrame>,
    },
    Svg {
        natural_w: f32,
        natural_h: f32,
        tree: Box<resvg::usvg::Tree>,
    },
}

impl LoadedImage {
    pub fn natural_size(&self) -> (f32, f32) {
        match self {
            LoadedImage::Static { width, height, .. }
            | LoadedImage::Animated { width, height, .. } => (*width as f32, *height as f32),
            LoadedImage::Svg {
                natural_w,
                natural_h,
                ..
            } => (*natural_w, *natural_h),
        }
    }
}

pub struct ImageLoadResult {
    pub load_id: u64,
    pub path: PathBuf,
    pub outcome: Result<LoadedImage, String>,
}

struct LoadRequest {
    hwnd_raw: isize,
    load_id: u64,
    path: PathBuf,
}

/// Shared single-thread background image decoder serving all viewer windows in the process.
pub struct AsyncImageLoader {
    tx: mpsc::Sender<LoadRequest>,
    next_id: AtomicU64,
    latest_by_window: Arc<Mutex<HashMap<isize, u64>>>,
    completed_by_window: Arc<Mutex<HashMap<isize, ImageLoadResult>>>,
}

impl AsyncImageLoader {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<LoadRequest>();
        let latest_by_window: Arc<Mutex<HashMap<isize, u64>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let completed_by_window: Arc<Mutex<HashMap<isize, ImageLoadResult>>> =
            Arc::new(Mutex::new(HashMap::new()));

        let latest_bg = Arc::clone(&latest_by_window);
        let completed_bg = Arc::clone(&completed_by_window);

        std::thread::Builder::new()
            .name("pictorial-image-loader".to_string())
            .spawn(move || {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let wic_factory: Option<IWICImagingFactory> = unsafe {
                    CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()
                };

                while let Ok(first) = rx.recv() {
                    // Coalesce queued requests keeping only the latest per window.
                    let mut batch: Vec<LoadRequest> = vec![first];
                    while let Ok(req) = rx.try_recv() {
                        if let Some(existing) =
                            batch.iter_mut().find(|r| r.hwnd_raw == req.hwnd_raw)
                        {
                            *existing = req;
                        } else {
                            batch.push(req);
                        }
                    }

                    for req in batch {
                        let still_latest = latest_bg
                            .lock()
                            .ok()
                            .and_then(|m| m.get(&req.hwnd_raw).copied())
                            == Some(req.load_id);
                        if !still_latest {
                            continue;
                        }

                        let outcome = load_image_sync(&req.path, wic_factory.as_ref());

                        let still_latest_after = latest_bg
                            .lock()
                            .ok()
                            .and_then(|m| m.get(&req.hwnd_raw).copied())
                            == Some(req.load_id);
                        if !still_latest_after {
                            continue;
                        }

                        if let Ok(mut map) = completed_bg.lock() {
                            map.insert(
                                req.hwnd_raw,
                                ImageLoadResult {
                                    load_id: req.load_id,
                                    path: req.path,
                                    outcome,
                                },
                            );
                        }

                        unsafe {
                            let _ = PostMessageW(
                                Some(HWND(req.hwnd_raw as *mut _)),
                                WM_APP_IMAGE_LOADED,
                                WPARAM(req.load_id as usize),
                                LPARAM(0),
                            );
                        }
                    }
                }

                unsafe {
                    CoUninitialize();
                }
            })
            .expect("Failed to spawn shared image loader thread");

        Self {
            tx,
            next_id: AtomicU64::new(0),
            latest_by_window,
            completed_by_window,
        }
    }

    pub fn request(&self, hwnd: HWND, path: PathBuf) -> u64 {
        let hwnd_raw = hwnd.0 as isize;
        let id = self.next_id.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut map) = self.latest_by_window.lock() {
            map.insert(hwnd_raw, id);
        }
        if let Ok(mut map) = self.completed_by_window.lock() {
            map.remove(&hwnd_raw);
        }
        let _ = self.tx.send(LoadRequest {
            hwnd_raw,
            load_id: id,
            path,
        });
        id
    }

    pub fn cancel_for_window(&self, hwnd: HWND) {
        let hwnd_raw = hwnd.0 as isize;
        let id = self.next_id.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut map) = self.latest_by_window.lock() {
            map.insert(hwnd_raw, id);
        }
        if let Ok(mut map) = self.completed_by_window.lock() {
            map.remove(&hwnd_raw);
        }
    }

    pub fn remove_window(&self, hwnd: HWND) {
        let hwnd_raw = hwnd.0 as isize;
        if let Ok(mut map) = self.latest_by_window.lock() {
            map.remove(&hwnd_raw);
        }
        if let Ok(mut map) = self.completed_by_window.lock() {
            map.remove(&hwnd_raw);
        }
    }

    pub fn take_completed(&self, hwnd: HWND) -> Option<ImageLoadResult> {
        let hwnd_raw = hwnd.0 as isize;
        self.completed_by_window
            .lock()
            .ok()
            .and_then(|mut map| map.remove(&hwnd_raw))
    }
}

fn svg_fontdb() -> &'static Arc<resvg::usvg::fontdb::Database> {
    static DB: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        if let Ok(windir) = std::env::var("WINDIR") {
            db.load_fonts_dir(Path::new(&windir).join("Fonts"));
        } else {
            db.load_fonts_dir(r"C:\Windows\Fonts");
        }
        if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
            db.load_fonts_dir(
                Path::new(&local_app_data)
                    .join("Microsoft")
                    .join("Windows")
                    .join("Fonts"),
            );
        }
        Arc::new(db)
    })
}

pub fn rasterize_svg(
    tree: &resvg::usvg::Tree,
    target_w: u32,
    target_h: u32,
) -> Result<(u32, u32, Vec<u8>), String> {
    let w = target_w.clamp(1, 4096);
    let h = target_h.clamp(1, 4096);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(w, h)
        .ok_or_else(|| "Не удалось выделить буфер для SVG".to_string())?;

    let size = tree.size();
    let sx = w as f32 / size.width().max(1.0);
    let sy = h as f32 / size.height().max(1.0);
    let transform = resvg::tiny_skia::Transform::from_scale(sx, sy);
    resvg::render(tree, transform, &mut pixmap.as_mut());

    // tiny_skia outputs premultiplied RGBA8; swap R & B in-place for premultiplied BGRA8.
    let mut data = pixmap.take();
    for px in data.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Ok((w, h, data))
}

fn rgba_to_pbgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; rgba.len()];
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3] as u32;
        if a == 255 {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = 255;
        } else if a == 0 {
            dst[0] = 0;
            dst[1] = 0;
            dst[2] = 0;
            dst[3] = 0;
        } else {
            dst[0] = ((src[2] as u32 * a + 127) / 255) as u8;
            dst[1] = ((src[1] as u32 * a + 127) / 255) as u8;
            dst[2] = ((src[0] as u32 * a + 127) / 255) as u8;
            dst[3] = a as u8;
        }
    }
    out
}

fn delay_to_ms(delay: image::Delay) -> u32 {
    let (numer, denom) = delay.numer_denom_ms();
    let ms = if denom == 0 {
        100
    } else {
        (numer as f64 / denom as f64).round() as u32
    };
    if ms < 16 {
        if ms == 0 { 100 } else { 16 }
    } else {
        ms
    }
}

fn load_svg(path: &Path) -> Result<LoadedImage, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let mut opt = resvg::usvg::Options::default();
    opt.fontdb = Arc::clone(svg_fontdb());
    let tree = resvg::usvg::Tree::from_data(&bytes, &opt).map_err(|e| e.to_string())?;
    let size = tree.size();
    Ok(LoadedImage::Svg {
        natural_w: size.width().max(1.0),
        natural_h: size.height().max(1.0),
        tree: Box::new(tree),
    })
}

fn load_gif(path: &Path) -> Result<LoadedImage, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let decoder = GifDecoder::new(BufReader::new(file)).map_err(|e| e.to_string())?;
    let (width, height) = decoder.dimensions();
    let mut frames = Vec::new();
    let mut total_bytes = 0usize;

    for frame_res in decoder.into_frames() {
        let frame = frame_res.map_err(|e| e.to_string())?;
        let delay_ms = delay_to_ms(frame.delay());
        let buf = frame.into_buffer();
        let fw = buf.width();
        let fh = buf.height();
        let bgra = rgba_to_pbgra(buf.as_raw());
        total_bytes = total_bytes.saturating_add(bgra.len());
        frames.push(ImageFrame {
            width: fw,
            height: fh,
            bgra,
            delay_ms,
        });
        if frames.len() >= MAX_ANIMATED_FRAMES || total_bytes >= MAX_ANIMATED_BYTES {
            break;
        }
    }

    if frames.is_empty() {
        return Err("GIF не содержит кадров".to_string());
    }
    if frames.len() == 1 {
        let first = frames.remove(0);
        return Ok(LoadedImage::Static {
            width: first.width,
            height: first.height,
            bgra: first.bgra,
        });
    }

    Ok(LoadedImage::Animated {
        width: width.max(1),
        height: height.max(1),
        frames,
    })
}

fn load_webp(path: &Path) -> Result<LoadedImage, String> {
    let file = File::open(path).map_err(|e| e.to_string())?;
    let mut decoder = WebPDecoder::new(BufReader::new(file)).map_err(|e| e.to_string())?;
    if decoder.has_animation() {
        let (width, height) = decoder.dimensions();
        let mut frames = Vec::new();
        let mut total_bytes = 0usize;
        for frame_res in decoder.into_frames() {
            let frame = frame_res.map_err(|e| e.to_string())?;
            let delay_ms = delay_to_ms(frame.delay());
            let buf = frame.into_buffer();
            let fw = buf.width();
            let fh = buf.height();
            let bgra = rgba_to_pbgra(buf.as_raw());
            total_bytes = total_bytes.saturating_add(bgra.len());
            frames.push(ImageFrame {
                width: fw,
                height: fh,
                bgra,
                delay_ms,
            });
            if frames.len() >= MAX_ANIMATED_FRAMES || total_bytes >= MAX_ANIMATED_BYTES {
                break;
            }
        }
        if frames.len() > 1 {
            return Ok(LoadedImage::Animated {
                width: width.max(1),
                height: height.max(1),
                frames,
            });
        } else if let Some(first) = frames.into_iter().next() {
            return Ok(LoadedImage::Static {
                width: first.width,
                height: first.height,
                bgra: first.bgra,
            });
        }
        return Err("WebP не содержит кадров".to_string());
    }

    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    let rgba = downscale_if_huge(img).into_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    let bgra = rgba_to_pbgra(rgba.as_raw());
    Ok(LoadedImage::Static {
        width,
        height,
        bgra,
    })
}

fn downscale_if_huge(img: DynamicImage) -> DynamicImage {
    if img.width() > MAX_RASTER_DIMENSION || img.height() > MAX_RASTER_DIMENSION {
        img.resize(
            MAX_RASTER_DIMENSION,
            MAX_RASTER_DIMENSION,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    }
}

fn load_via_image_crate(path: &Path) -> Result<LoadedImage, String> {
    let reader = ImageReader::open(path)
        .map_err(|e| e.to_string())?
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    img.apply_orientation(orientation);
    let rgba = downscale_if_huge(img).into_rgba8();
    let width = rgba.width();
    let height = rgba.height();
    let bgra = rgba_to_pbgra(rgba.as_raw());
    Ok(LoadedImage::Static {
        width,
        height,
        bgra,
    })
}

fn wic_orientation_transform(orientation: u16) -> Option<WICBitmapTransformOptions> {
    match orientation {
        2 => Some(WICBitmapTransformFlipHorizontal),
        3 => Some(WICBitmapTransformRotate180),
        4 => Some(WICBitmapTransformFlipVertical),
        5 => Some(WICBitmapTransformOptions(
            WICBitmapTransformRotate90.0 | WICBitmapTransformFlipHorizontal.0,
        )),
        6 => Some(WICBitmapTransformRotate90),
        7 => Some(WICBitmapTransformOptions(
            WICBitmapTransformRotate270.0 | WICBitmapTransformFlipHorizontal.0,
        )),
        8 => Some(WICBitmapTransformRotate270),
        _ => None,
    }
}

fn read_wic_exif_orientation(
    frame: &windows::Win32::Graphics::Imaging::IWICBitmapFrameDecode,
) -> u16 {
    unsafe {
        let Ok(reader) = frame.GetMetadataQueryReader() else {
            return 1;
        };
        for query in ["/app1/ifd/{ushort=274}", "/ifd/{ushort=274}"] {
            let wide: Vec<u16> = query.encode_utf16().chain(std::iter::once(0)).collect();
            let mut value = PROPVARIANT::default();
            if reader
                .GetMetadataByName(PCWSTR(wide.as_ptr()), &mut value)
                .is_ok()
            {
                if let Ok(orient) = u16::try_from(&value) {
                    if (1..=8).contains(&orient) {
                        return orient;
                    }
                }
            }
        }
        1
    }
}

fn load_via_wic(path: &Path, factory: &IWICImagingFactory) -> Result<LoadedImage, String> {
    unsafe {
        let wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let decoder = factory
            .CreateDecoderFromFilename(
                PCWSTR(wide.as_ptr()),
                None,
                GENERIC_READ,
                WICDecodeMetadataCacheOnDemand,
            )
            .map_err(|e| e.to_string())?;

        let frame = decoder.GetFrame(0).map_err(|e| e.to_string())?;
        let orientation = read_wic_exif_orientation(&frame);

        let mut source: IWICBitmapSource = frame.into();

        if let Some(transform) = wic_orientation_transform(orientation) {
            if let Ok(rotator) = factory.CreateBitmapFlipRotator() {
                if rotator.Initialize(&source, transform).is_ok() {
                    source = rotator.into();
                }
            }
        }

        let mut width = 0u32;
        let mut height = 0u32;
        source
            .GetSize(&mut width, &mut height)
            .map_err(|e| e.to_string())?;

        if width == 0 || height == 0 {
            return Err("Пустое изображение".to_string());
        }

        if width > MAX_RASTER_DIMENSION || height > MAX_RASTER_DIMENSION {
            let ratio = (MAX_RASTER_DIMENSION as f64 / width as f64)
                .min(MAX_RASTER_DIMENSION as f64 / height as f64);
            let new_w = ((width as f64 * ratio).round() as u32).max(1);
            let new_h = ((height as f64 * ratio).round() as u32).max(1);
            if let Ok(scaler) = factory.CreateBitmapScaler() {
                if scaler
                    .Initialize(
                        &source,
                        new_w,
                        new_h,
                        windows::Win32::Graphics::Imaging::WICBitmapInterpolationModeFant,
                    )
                    .is_ok()
                {
                    source = scaler.into();
                    width = new_w;
                    height = new_h;
                }
            }
        }

        let converter = factory.CreateFormatConverter().map_err(|e| e.to_string())?;
        converter
            .Initialize(
                &source,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .map_err(|e| e.to_string())?;

        let stride = width
            .checked_mul(4)
            .ok_or_else(|| "Переполнение размера изображения".to_string())?;
        let byte_len = (stride as usize)
            .checked_mul(height as usize)
            .ok_or_else(|| "Переполнение размера изображения".to_string())?;
        let mut bgra = vec![0u8; byte_len];

        converter
            .CopyPixels(std::ptr::null(), stride, &mut bgra)
            .map_err(|e| e.to_string())?;

        Ok(LoadedImage::Static {
            width,
            height,
            bgra,
        })
    }
}

pub fn load_image_sync(path: &Path, wic: Option<&IWICImagingFactory>) -> Result<LoadedImage, String> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();

    match ext.as_str() {
        "svg" => load_svg(path),
        "gif" => load_gif(path).or_else(|_| {
            wic.ok_or_else(|| "WIC недоступен".to_string())
                .and_then(|f| load_via_wic(path, f))
        }),
        "webp" => load_webp(path).or_else(|_| {
            wic.ok_or_else(|| "WIC недоступен".to_string())
                .and_then(|f| load_via_wic(path, f))
        }),
        _ => {
            if let Some(factory) = wic {
                if let Ok(loaded) = load_via_wic(path, factory) {
                    return Ok(loaded);
                }
            }
            load_via_image_crate(path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_png_and_svg_and_animated_gif() {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let wic: Option<IWICImagingFactory> = unsafe {
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()
        };
        let png_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("icon.png");
        let loaded_png = load_image_sync(&png_path, wic.as_ref()).expect("load assets/icon.png");
        let (pw, ph) = loaded_png.natural_size();
        assert!(pw > 0.0 && ph > 0.0);

        let tmp = std::env::temp_dir().join("pictorial_test_vector.svg");
        std::fs::write(
            &tmp,
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="60"><rect width="120" height="60" fill="#336699"/></svg>"##,
        )
        .unwrap();
        let loaded_svg = load_image_sync(&tmp, None).expect("load test svg");
        let _ = std::fs::remove_file(&tmp);
        match loaded_svg {
            LoadedImage::Svg {
                natural_w,
                natural_h,
                tree,
            } => {
                assert!((natural_w - 120.0).abs() < 0.01);
                assert!((natural_h - 60.0).abs() < 0.01);
                let (rw, rh, bgra) = rasterize_svg(&tree, 240, 120).expect("rasterize svg");
                assert_eq!((rw, rh), (240, 120));
                assert_eq!(bgra.len(), 240 * 120 * 4);
                assert_eq!(&bgra[0..4], &[0x99, 0x66, 0x33, 0xFF]);
            }
            _ => panic!("expected SVG variant"),
        }

        let gif_path = std::env::temp_dir().join("pictorial_test_anim.gif");
        {
            use image::codecs::gif::GifEncoder;
            use image::{Delay, Frame, Rgba, RgbaImage};
            let file = File::create(&gif_path).unwrap();
            let mut enc = GifEncoder::new(file);
            let f1 = Frame::from_parts(
                RgbaImage::from_pixel(4, 4, Rgba([255, 0, 0, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(50, 1),
            );
            let f2 = Frame::from_parts(
                RgbaImage::from_pixel(4, 4, Rgba([0, 0, 255, 255])),
                0,
                0,
                Delay::from_numer_denom_ms(80, 1),
            );
            enc.encode_frames([f1, f2]).unwrap();
        }
        let loaded_gif = load_image_sync(&gif_path, None).expect("load animated gif");
        let _ = std::fs::remove_file(&gif_path);
        match loaded_gif {
            LoadedImage::Animated {
                width,
                height,
                frames,
            } => {
                assert_eq!((width, height), (4, 4));
                assert_eq!(frames.len(), 2);
                assert_eq!(frames[0].delay_ms, 50);
                assert_eq!(frames[1].delay_ms, 80);
            }
            _ => panic!("expected Animated GIF variant"),
        }
    }
}
