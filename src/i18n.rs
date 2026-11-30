use windows::Win32::Globalization::GetUserDefaultUILanguage;

const LANG_RUSSIAN_PRIMARY: u16 = 0x19;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Ru,
    En,
}

#[derive(Clone, Copy, Debug)]
pub struct Strings {
    pub locale: &'static str,
    pub open_button: &'static str,
    pub play: &'static str,
    pub pause: &'static str,
    pub pin_window: &'static str,
    pub unpin_window: &'static str,
    pub close: &'static str,
    pub volume: &'static str,
    pub filter_media: &'static str,
    pub filter_images: &'static str,
    pub filter_videos: &'static str,
    pub err_video_unsupported: &'static str,
    pub err_image_failed: &'static str,
}

pub const STRINGS_RU: Strings = Strings {
    locale: "ru-RU",
    open_button: "Открыть изображение или видео",
    play: "Воспроизвести",
    pause: "Пауза",
    pin_window: "Закрепить поверх окон",
    unpin_window: "Открепить окно",
    close: "Закрыть",
    volume: "Громкость",
    filter_media: "Медиафайлы",
    filter_images: "Изображения",
    filter_videos: "Видео",
    err_video_unsupported: "Формат видео не поддерживается системой",
    err_image_failed: "Не удалось открыть изображение",
};

pub const STRINGS_EN: Strings = Strings {
    locale: "en-US",
    open_button: "Open image or video",
    play: "Play",
    pause: "Pause",
    pin_window: "Pin on top",
    unpin_window: "Unpin window",
    close: "Close",
    volume: "Volume",
    filter_media: "Media files",
    filter_images: "Images",
    filter_videos: "Videos",
    err_video_unsupported: "Video format is not supported by the system",
    err_image_failed: "Failed to open image",
};

impl Language {
    pub fn strings(self) -> &'static Strings {
        match self {
            Language::Ru => &STRINGS_RU,
            Language::En => &STRINGS_EN,
        }
    }

    pub fn from_lang_id(lang_id: u16) -> Self {
        let primary = lang_id & 0x03FF;
        if primary == LANG_RUSSIAN_PRIMARY {
            Language::Ru
        } else {
            Language::En
        }
    }

    pub fn detect() -> Self {
        if let Ok(override_lang) = std::env::var("PICTORIAL_LANG") {
            let v = override_lang.trim().to_ascii_lowercase();
            if v.starts_with("ru") {
                return Language::Ru;
            }
            if v.starts_with("en") {
                return Language::En;
            }
        }

        let lang_id = unsafe { GetUserDefaultUILanguage() };
        Self::from_lang_id(lang_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_russian_and_english_from_windows_langid() {
        assert_eq!(Language::from_lang_id(0x0419), Language::Ru); // ru-RU
        assert_eq!(Language::from_lang_id(0x0819), Language::Ru); // ru-MD
        assert_eq!(Language::from_lang_id(0x0409), Language::En); // en-US
        assert_eq!(Language::from_lang_id(0x0809), Language::En); // en-GB
        assert_eq!(Language::from_lang_id(0x0407), Language::En); // de-DE -> English fallback
    }
}
