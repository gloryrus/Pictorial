use std::path::PathBuf;

use crate::geometry::clamp_f64;
use crate::media::VIDEO_SPEEDS;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MonitorPreference {
    pub device_name: String,
    pub origin_x: i32,
    pub origin_y: i32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct AppPreferences {
    pub playback_rate: f64,
    pub volume: f64,
    pub monitor: Option<MonitorPreference>,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            playback_rate: 1.0,
            volume: 1.0,
            monitor: None,
        }
    }
}

pub fn is_supported_playback_rate(rate: f64) -> bool {
    VIDEO_SPEEDS.iter().any(|&s| (s - rate).abs() < 1e-6)
}

fn prefs_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)?;
    Some(base.join("Pictorial").join("preferences.json"))
}

fn extract_json_number(json: &str, key: &str) -> Option<f64> {
    let needle = format!("\"{key}\"");
    let start = json.find(&needle)? + needle.len();
    let rest = json[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || matches!(c, '.' | '-' | '+' | 'e' | 'E')))
        .unwrap_or(rest.len());
    rest[..end].parse::<f64>().ok()
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let start = json.find(&needle)? + needle.len();
    let rest = json[start..].trim_start();
    let rest = rest.strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                other => out.push(other),
            },
            other => out.push(other),
        }
    }
    None
}

fn escape_json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out
}

pub fn parse_preferences(raw: &str) -> AppPreferences {
    let default = AppPreferences::default();
    let rate = extract_json_number(raw, "playbackRate")
        .filter(|&r| r.is_finite() && is_supported_playback_rate(r))
        .unwrap_or(default.playback_rate);
    let volume = extract_json_number(raw, "volume")
        .filter(|v| v.is_finite())
        .map(|v| clamp_f64(v, 0.0, 1.0))
        .unwrap_or(default.volume);

    let monitor = extract_json_string(raw, "monitorName")
        .filter(|s| !s.is_empty())
        .map(|device_name| MonitorPreference {
            device_name,
            origin_x: extract_json_number(raw, "monitorX")
                .filter(|v| v.is_finite())
                .map(|v| v.round() as i32)
                .unwrap_or(0),
            origin_y: extract_json_number(raw, "monitorY")
                .filter(|v| v.is_finite())
                .map(|v| v.round() as i32)
                .unwrap_or(0),
        });

    AppPreferences {
        playback_rate: rate,
        volume,
        monitor,
    }
}

pub fn serialize_preferences(prefs: &AppPreferences) -> String {
    let vol = clamp_f64(prefs.volume, 0.0, 1.0);
    if let Some(ref mon) = prefs.monitor {
        format!(
            "{{\"playbackRate\":{},\"volume\":{:.4},\"monitorName\":\"{}\",\"monitorX\":{},\"monitorY\":{}}}",
            prefs.playback_rate,
            vol,
            escape_json_string(&mon.device_name),
            mon.origin_x,
            mon.origin_y,
        )
    } else {
        format!("{{\"playbackRate\":{},\"volume\":{:.4}}}", prefs.playback_rate, vol)
    }
}

pub fn load_preferences() -> AppPreferences {
    let Some(path) = prefs_path() else {
        return AppPreferences::default();
    };
    match std::fs::read_to_string(path) {
        Ok(raw) => parse_preferences(&raw),
        Err(_) => AppPreferences::default(),
    }
}

pub fn save_preferences(prefs: &AppPreferences) {
    let Some(path) = prefs_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, serialize_preferences(prefs));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_preferences_including_monitor() {
        let prefs = AppPreferences {
            playback_rate: 1.5,
            volume: 0.42,
            monitor: Some(MonitorPreference {
                device_name: r"\\.\DISPLAY2".to_string(),
                origin_x: 1920,
                origin_y: 0,
            }),
        };
        let raw = serialize_preferences(&prefs);
        let parsed = parse_preferences(&raw);
        assert!((parsed.playback_rate - 1.5).abs() < 1e-6);
        assert!((parsed.volume - 0.42).abs() < 1e-3);
        assert_eq!(parsed.monitor, prefs.monitor);

        let invalid = parse_preferences("{\"playbackRate\": 9.0, \"volume\": 5.0}");
        assert_eq!(invalid.playback_rate, 1.0);
        assert_eq!(invalid.volume, 1.0);
        assert!(invalid.monitor.is_none());
    }
}
