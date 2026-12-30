//! Sidecar subtitle detection, bounded decoding, and WebVTT conversion.
//!
//! Subtitle files are hostile input (AGENTS.md §5.2): every stage enforces
//! size/cue caps, strips control characters, and escapes cue text so SRT/ASS
//! markup cannot become active WebVTT markup.

use std::path::{Path, PathBuf};

/// Maximum encoded subtitle file size accepted.
pub const MAX_SUBTITLE_INPUT_BYTES: usize = 4 * 1024 * 1024;
/// Maximum decoded text/output size.
pub const MAX_SUBTITLE_OUTPUT_BYTES: usize = 8 * 1024 * 1024;
/// Maximum cues accepted per track.
pub const MAX_SUBTITLE_CUES: usize = 20_000;
/// Maximum characters in one cue payload before escaping.
pub const MAX_CUE_CHARS: usize = 1_000;
/// Maximum sidecar tracks returned for one media file.
pub const MAX_SIDECAR_SUBTITLES: usize = 16;

/// Supported subtitle container formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SubtitleFormat {
    /// SubRip (`.srt`).
    Srt,
    /// WebVTT (`.vtt`).
    Vtt,
    /// Advanced SubStation Alpha (`.ass`).
    Ass,
}

impl SubtitleFormat {
    /// Detects a format from a path extension (case-insensitive).
    #[must_use]
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        match extension.as_str() {
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            "ass" => Some(Self::Ass),
            _ => None,
        }
    }

    /// Lowercase extension without the dot.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Srt => "srt",
            Self::Vtt => "vtt",
            Self::Ass => "ass",
        }
    }
}

/// Detects format by path extension.
#[must_use]
pub fn detect_subtitle_format(path: &Path) -> Option<SubtitleFormat> {
    SubtitleFormat::from_path(path)
}

/// Errors produced while decoding or converting a subtitle file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SubtitleError {
    /// Encoded input exceeded the byte cap.
    #[error("subtitle input exceeds {limit} bytes")]
    InputTooLarge {
        /// Inclusive byte limit.
        limit: usize,
    },
    /// Decoded or converted output exceeded the cap.
    #[error("subtitle output exceeds {limit} bytes")]
    OutputTooLarge {
        /// Inclusive byte limit.
        limit: usize,
    },
    /// Input was empty or contained only whitespace.
    #[error("subtitle input is empty")]
    Empty,
    /// Input looked like binary data rather than text.
    #[error("subtitle input is binary")]
    Binary,
    /// A WebVTT file lacked the required `WEBVTT` header.
    #[error("subtitle is not valid WebVTT")]
    InvalidVtt,
    /// No valid cues could be parsed from the document.
    #[error("subtitle contains no valid cues")]
    NoValidCues,
    /// Cue count exceeded the cap.
    #[error("subtitle exceeds {limit} cues")]
    TooManyCues {
        /// Inclusive cue limit.
        limit: usize,
    },
    /// A cue payload exceeded the per-cue character cap.
    #[error("subtitle cue exceeds {limit} characters")]
    CueTooLong {
        /// Inclusive character limit.
        limit: usize,
    },
}

/// A discovered sidecar subtitle file for one media file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SidecarSubtitle {
    /// Absolute or candidate path to the subtitle file.
    pub path: PathBuf,
    /// Detected container format.
    pub format: SubtitleFormat,
    /// Language suffix when the file name is `stem.<lang>.<ext>`.
    pub language: Option<String>,
    /// Display label derived from the file name (never HTML).
    pub label: String,
}

/// Finds sidecar subtitles among known sibling file paths.
///
/// A candidate matches when it has a supported extension, shares the media
/// file's parent directory, and its file stem is either the media stem or
/// `media_stem.<lang>`. Matching is case-insensitive; results are sorted and
/// capped at [`MAX_SIDECAR_SUBTITLES`].
#[must_use]
pub fn detect_sidecar_subtitles(
    media_path: &Path,
    candidates: impl IntoIterator<Item = PathBuf>,
) -> Vec<SidecarSubtitle> {
    let Some(media_stem) = media_path.file_stem().and_then(|stem| stem.to_str()) else {
        return Vec::new();
    };
    let media_stem_lower = media_stem.to_ascii_lowercase();
    let media_parent = media_path.parent();
    let mut tracks = Vec::new();
    for candidate in candidates {
        let Some(format) = SubtitleFormat::from_path(&candidate) else {
            continue;
        };
        if candidate.parent() != media_parent {
            continue;
        }
        let Some(stem) = candidate.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let stem_lower = stem.to_ascii_lowercase();
        let language = if stem_lower == media_stem_lower {
            None
        } else if let Some(rest) = stem_lower.strip_prefix(&media_stem_lower)
            && let Some(language) = rest.strip_prefix('.')
            && !language.is_empty()
            && language.len() <= 16
        {
            Some(language.to_owned())
        } else {
            continue;
        };
        let label = language.clone().unwrap_or_else(|| "Default".to_owned());
        tracks.push(SidecarSubtitle {
            path: candidate,
            format,
            language,
            label,
        });
    }
    tracks.sort_by(|left, right| left.path.cmp(&right.path));
    tracks.dedup_by(|left, right| left.path == right.path);
    tracks.truncate(MAX_SIDECAR_SUBTITLES);
    tracks
}

/// Decodes subtitle bytes to text with BOM/UTF-8/encoding detection and caps.
pub fn decode_subtitle(bytes: &[u8]) -> Result<String, SubtitleError> {
    if bytes.len() > MAX_SUBTITLE_INPUT_BYTES {
        return Err(SubtitleError::InputTooLarge {
            limit: MAX_SUBTITLE_INPUT_BYTES,
        });
    }
    if bytes.is_empty() {
        return Err(SubtitleError::Empty);
    }
    let text = decode_bytes(bytes)?;
    let normalized = normalize_newlines(text.trim_start_matches('\u{feff}'));
    if normalized.trim().is_empty() {
        return Err(SubtitleError::Empty);
    }
    if normalized.len() > MAX_SUBTITLE_OUTPUT_BYTES {
        return Err(SubtitleError::OutputTooLarge {
            limit: MAX_SUBTITLE_OUTPUT_BYTES,
        });
    }
    Ok(normalized)
}

fn decode_bytes(bytes: &[u8]) -> Result<String, SubtitleError> {
    // BOM handling first; UTF-16 contains NUL bytes legitimately.
    if let Some((encoding, bom_len)) = encoding_rs::Encoding::for_bom(bytes) {
        let body = bytes.get(bom_len..).unwrap_or_default();
        let (decoded, _) = encoding.decode_without_bom_handling(body);
        return Ok(decoded.into_owned());
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        if looks_binary(bytes) {
            return Err(SubtitleError::Binary);
        }
        return Ok(text.to_owned());
    }
    if bytes.contains(&0) {
        return Err(SubtitleError::Binary);
    }
    let mut detector = chardetng::EncodingDetector::new(chardetng::Iso2022JpDetection::Deny);
    detector.feed(bytes, true);
    let encoding = detector.guess(None, chardetng::Utf8Detection::Allow);
    let (decoded, _) = encoding.decode_without_bom_handling(bytes);
    Ok(decoded.into_owned())
}

fn looks_binary(bytes: &[u8]) -> bool {
    let sample = bytes.get(..bytes.len().min(4096)).unwrap_or_default();
    if sample.contains(&0) {
        return true;
    }
    let control = sample
        .iter()
        .filter(|byte| {
            let value = **byte;
            value < 0x20 && !matches!(value, b'\n' | b'\r' | b'\t')
        })
        .count();
    control.saturating_mul(10) > sample.len()
}

fn normalize_newlines(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

/// Converts SRT, ASS, or VTT bytes to validated WebVTT text.
pub fn convert_to_vtt(format: SubtitleFormat, bytes: &[u8]) -> Result<String, SubtitleError> {
    let text = decode_subtitle(bytes)?;
    let vtt = match format {
        SubtitleFormat::Vtt => validate_vtt(&text)?,
        SubtitleFormat::Srt => {
            let cues = parse_cues(&text, parse_srt_cues)?;
            render_vtt(&cues)?
        }
        SubtitleFormat::Ass => {
            let cues = parse_cues(&text, parse_ass_cues)?;
            render_vtt(&cues)?
        }
    };
    if vtt.len() > MAX_SUBTITLE_OUTPUT_BYTES {
        return Err(SubtitleError::OutputTooLarge {
            limit: MAX_SUBTITLE_OUTPUT_BYTES,
        });
    }
    Ok(vtt)
}

fn validate_vtt(text: &str) -> Result<String, SubtitleError> {
    let first_line = text.lines().next().unwrap_or_default();
    if !(first_line == "WEBVTT"
        || first_line.starts_with("WEBVTT ")
        || first_line.starts_with("WEBVTT\t"))
    {
        return Err(SubtitleError::InvalidVtt);
    }
    let mut cleaned = String::with_capacity(text.len());
    let mut cues = 0_usize;
    for (index, line) in text.split('\n').enumerate() {
        if line.contains('\0') {
            return Err(SubtitleError::Binary);
        }
        // Control characters other than tab are rejected; CR was normalized.
        if line.chars().any(|ch| ch != '\t' && ch.is_control()) {
            return Err(SubtitleError::InvalidVtt);
        }
        if index > 0 && line.contains("-->") {
            cues = cues.saturating_add(1);
            if cues > MAX_SUBTITLE_CUES {
                return Err(SubtitleError::TooManyCues {
                    limit: MAX_SUBTITLE_CUES,
                });
            }
        }
        if index > 0 {
            cleaned.push('\n');
        }
        cleaned.push_str(line);
    }
    if !cleaned.ends_with('\n') {
        cleaned.push('\n');
    }
    Ok(cleaned)
}

struct Cue {
    start_ms: u64,
    end_ms: u64,
    text: String,
}

fn parse_cues(
    text: &str,
    parser: fn(&str) -> Vec<(u64, u64, String)>,
) -> Result<Vec<Cue>, SubtitleError> {
    let raw = parser(text);
    if raw.is_empty() {
        return Err(SubtitleError::NoValidCues);
    }
    if raw.len() > MAX_SUBTITLE_CUES {
        return Err(SubtitleError::TooManyCues {
            limit: MAX_SUBTITLE_CUES,
        });
    }
    let mut cues = Vec::with_capacity(raw.len());
    for (start_ms, end_ms, payload) in raw {
        if end_ms <= start_ms {
            continue;
        }
        if payload.chars().count() > MAX_CUE_CHARS {
            return Err(SubtitleError::CueTooLong {
                limit: MAX_CUE_CHARS,
            });
        }
        let text = sanitize_cue_text(&payload);
        if text.is_empty() {
            continue;
        }
        cues.push(Cue {
            start_ms,
            end_ms,
            text,
        });
    }
    if cues.is_empty() {
        return Err(SubtitleError::NoValidCues);
    }
    cues.sort_by_key(|cue| (cue.start_ms, cue.end_ms));
    Ok(cues)
}

fn sanitize_cue_text(input: &str) -> String {
    let mut cleaned = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\n' => cleaned.push('\n'),
            '\t' => cleaned.push(' '),
            other if other.is_control() => {}
            other => cleaned.push(other),
        }
    }
    let trimmed = cleaned.trim();
    let mut escaped = String::with_capacity(trimmed.len());
    for ch in trimmed.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            other => escaped.push(other),
        }
    }
    escaped
}

/// Renders sorted cues as WebVTT with explicit identifiers.
fn render_vtt(cues: &[Cue]) -> Result<String, SubtitleError> {
    let mut out = String::from("WEBVTT\n\n");
    for (index, cue) in cues.iter().enumerate() {
        out.push_str(&(index + 1).to_string());
        out.push('\n');
        out.push_str(&format_timestamp(cue.start_ms));
        out.push_str(" --> ");
        out.push_str(&format_timestamp(cue.end_ms));
        out.push('\n');
        out.push_str(&cue.text);
        out.push_str("\n\n");
        if out.len() > MAX_SUBTITLE_OUTPUT_BYTES {
            return Err(SubtitleError::OutputTooLarge {
                limit: MAX_SUBTITLE_OUTPUT_BYTES,
            });
        }
    }
    Ok(out)
}

fn format_timestamp(ms: u64) -> String {
    let millis = ms % 1000;
    let total_seconds = ms / 1000;
    let seconds = total_seconds % 60;
    let total_minutes = total_seconds / 60;
    let minutes = total_minutes % 60;
    let hours = total_minutes / 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}.{millis:03}")
}

fn parse_srt_time(input: &str) -> Option<u64> {
    let input = input.trim();
    let (clock, millis_text) = input.split_once(',').or_else(|| input.split_once('.'))?;
    let mut parts = clock.split(':');
    let hours: u64 = parts.next()?.trim().parse().ok()?;
    let minutes: u64 = parts.next()?.trim().parse().ok()?;
    let seconds: u64 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() || minutes > 59 || seconds > 59 {
        return None;
    }
    let millis_text = millis_text.trim();
    if millis_text.is_empty()
        || millis_text.len() > 3
        || !millis_text.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let millis: u64 = millis_text.parse().ok()?;
    let millis = if millis_text.len() == 1 {
        millis * 100
    } else if millis_text.len() == 2 {
        millis * 10
    } else {
        millis
    };
    if millis > 999 {
        return None;
    }
    hours
        .checked_mul(3_600_000)?
        .checked_add(minutes.checked_mul(60_000)?)?
        .checked_add(seconds.checked_mul(1_000)?)?
        .checked_add(millis)
}

fn parse_srt_cues(text: &str) -> Vec<(u64, u64, String)> {
    let mut cues = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if line.trim().is_empty() {
            continue;
        }
        // Optional numeric identifier line before the timing line.
        let mut timing_line = line;
        if !line.contains("-->") {
            let Some(next) = lines.peek().copied() else {
                break;
            };
            if next.contains("-->") {
                let _ = lines.next();
                timing_line = next;
            } else {
                continue;
            }
        }
        let Some((left, right)) = timing_line.split_once("-->") else {
            continue;
        };
        let Some(start_ms) = parse_srt_time(left) else {
            continue;
        };
        let end_token = right.split_whitespace().next().unwrap_or_default();
        let Some(end_ms) = parse_srt_time(end_token) else {
            continue;
        };
        let mut payload = Vec::new();
        while let Some(next) = lines.peek().copied() {
            if next.trim().is_empty() {
                let _ = lines.next();
                break;
            }
            payload.push(next);
            let _ = lines.next();
        }
        cues.push((start_ms, end_ms, payload.join("\n")));
        if cues.len() > MAX_SUBTITLE_CUES {
            break;
        }
    }
    cues
}

fn parse_ass_time(input: &str) -> Option<u64> {
    let input = input.trim();
    let (clock, centis_text) = input.split_once('.')?;
    let mut parts = clock.split(':');
    let hours: u64 = parts.next()?.trim().parse().ok()?;
    let minutes: u64 = parts.next()?.trim().parse().ok()?;
    let seconds: u64 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() || minutes > 59 || seconds > 59 {
        return None;
    }
    if centis_text.is_empty()
        || centis_text.len() > 3
        || !centis_text.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let centis: u64 = centis_text.parse().ok()?;
    let millis = match centis_text.len() {
        1 => centis * 100,
        2 => centis * 10,
        _ => centis,
    };
    if millis > 999 {
        return None;
    }
    hours
        .checked_mul(3_600_000)?
        .checked_add(minutes.checked_mul(60_000)?)?
        .checked_add(seconds.checked_mul(1_000)?)?
        .checked_add(millis)
}

fn strip_ass_overrides(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut depth = 0_u32;
    for ch in input.chars() {
        match ch {
            '{' => depth = depth.saturating_add(1),
            '}' => depth = depth.saturating_sub(1),
            other if depth == 0 => out.push(other),
            _ => {}
        }
    }
    // Replace ASS line/space escapes after override stripping.
    let mut normalized = String::with_capacity(out.len());
    let mut chars = out.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('N' | 'n') => normalized.push('\n'),
                Some('h') => normalized.push(' '),
                Some(other) => {
                    normalized.push('\\');
                    normalized.push(other);
                }
                None => normalized.push('\\'),
            }
        } else {
            normalized.push(ch);
        }
    }
    normalized
}

fn parse_ass_cues(text: &str) -> Vec<(u64, u64, String)> {
    let mut cues = Vec::new();
    let mut in_events = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_events = line.eq_ignore_ascii_case("[events]");
            continue;
        }
        if !in_events {
            continue;
        }
        let Some((kind, rest)) = line.split_once(':') else {
            continue;
        };
        if !kind.trim().eq_ignore_ascii_case("Dialogue") {
            continue;
        }
        let fields: Vec<&str> = rest.splitn(10, ',').collect();
        let (Some(start), Some(end), Some(payload)) = (fields.get(1), fields.get(2), fields.get(9))
        else {
            continue;
        };
        let Some(start_ms) = parse_ass_time(start) else {
            continue;
        };
        let Some(end_ms) = parse_ass_time(end) else {
            continue;
        };
        let payload = strip_ass_overrides(payload);
        cues.push((start_ms, end_ms, payload));
        if cues.len() > MAX_SUBTITLE_CUES {
            break;
        }
    }
    cues
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use super::*;
    use proptest::prelude::*;

    #[test]
    fn srt_basic_conversion_escapes_markup_and_normalizes_times() {
        let input = b"1\r\n00:00:01,500 --> 00:00:03,250\r\nHello <b>&</b>\r\nsecond line\r\n\r\n2\r\n00:01:02,000 --> 00:01:03,000\r\nWorld\r\n";
        let vtt = convert_to_vtt(SubtitleFormat::Srt, input).expect("converts");
        assert!(vtt.starts_with("WEBVTT\n\n1\n00:00:01.500 --> 00:00:03.250\n"));
        assert!(vtt.contains("Hello &lt;b&gt;&amp;&lt;/b&gt;\nsecond line"));
        assert!(vtt.contains("00:01:02.000 --> 00:01:03.000\nWorld"));
    }

    #[test]
    fn srt_skips_invalid_and_bad_order_cues_and_sorts() {
        let input = b"00:00:05,000 --> 00:00:06,000\nLater\n\n00:00:01,000 --> 00:00:02,000\nEarlier\n\nbroken --> nope\nBad\n";
        let vtt = convert_to_vtt(SubtitleFormat::Srt, input).expect("converts");
        let earlier = vtt.find("Earlier").expect("earlier present");
        let later = vtt.find("Later").expect("later present");
        assert!(earlier < later);
        assert!(!vtt.contains("Bad"));
        assert!(vtt.contains("1\n00:00:01.000 --> 00:00:02.000"));
        assert!(vtt.contains("2\n00:00:05.000 --> 00:00:06.000"));
    }

    #[test]
    fn ass_conversion_strips_overrides_and_handles_commas_and_escapes() {
        let input = b"[Script Info]\nTitle: x\n\n[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.25,0:00:03.50,Default,,0,0,0,,{\\an8\\b1}Hello, {\\i1}world{\\i0}\\Nline two\nComment: 0,0:00:04.00,0:00:05.00,Default,,0,0,0,,ignored\nDialogue: 0,0:00:04.00,0:00:05.00,Default,,0,0,0,,<script>x</script>\n";
        let vtt = convert_to_vtt(SubtitleFormat::Ass, input).expect("converts");
        assert!(vtt.contains("00:00:01.250 --> 00:00:03.500\nHello, world\nline two"));
        assert!(!vtt.contains("ignored"));
        assert!(vtt.contains("&lt;script&gt;x&lt;/script&gt;"));
        assert!(!vtt.contains("\\an8"));
    }

    #[test]
    fn vtt_requires_header_and_caps_controls() {
        let good = b"WEBVTT\n\n00:00:00.000 --> 00:00:01.000\nHi\n";
        let vtt = convert_to_vtt(SubtitleFormat::Vtt, good).expect("valid");
        assert!(vtt.starts_with("WEBVTT"));
        assert!(matches!(
            convert_to_vtt(SubtitleFormat::Vtt, b"not vtt\n"),
            Err(SubtitleError::InvalidVtt)
        ));
        assert!(matches!(
            convert_to_vtt(SubtitleFormat::Vtt, b"WEBVTT\nbad\x01line\n"),
            Err(SubtitleError::InvalidVtt)
        ));
    }

    #[test]
    fn decoding_handles_boms_utf16_and_legacy_encodings() {
        let utf8_bom = b"\xEF\xBB\xBF1\n00:00:00,000 --> 00:00:01,000\nCaf\xC3\xA9\n";
        let text = decode_subtitle(utf8_bom).expect("utf8 bom");
        assert!(text.contains("Caf\u{e9}"));
        let mut utf16 = vec![0xFF_u8, 0xFE];
        for unit in "WEBVTT\n".encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        let decoded = decode_subtitle(&utf16).expect("utf16");
        assert_eq!(decoded, "WEBVTT\n");
        let latin1 = b"00:00:00,000 --> 00:00:01,000\nCaf\xE9\n";
        let decoded = decode_subtitle(latin1).expect("latin1");
        assert!(decoded.contains("Caf"));
    }

    #[test]
    fn hostile_sizes_binary_and_cue_limits_are_rejected() {
        let oversized = vec![b'a'; MAX_SUBTITLE_INPUT_BYTES + 1];
        assert!(matches!(
            convert_to_vtt(SubtitleFormat::Srt, &oversized),
            Err(SubtitleError::InputTooLarge { .. })
        ));
        let binary = b"\x00\x01\x02\x03\x00\x00\xFF\xFE";
        assert!(matches!(
            decode_subtitle(binary),
            Err(SubtitleError::Binary)
        ));
        let long_cue = "x".repeat(MAX_CUE_CHARS + 1);
        let srt = format!("00:00:00,000 --> 00:00:01,000\n{long_cue}\n");
        assert!(matches!(
            convert_to_vtt(SubtitleFormat::Srt, srt.as_bytes()),
            Err(SubtitleError::CueTooLong { .. })
        ));
        let mut many = String::new();
        for index in 0..=MAX_SUBTITLE_CUES {
            let end = index + 1;
            write!(
                many,
                "00:00:{:02},000 --> 00:00:{:02},000\ncue\n\n",
                index % 59,
                end % 59
            )
            .expect("format cue");
        }
        assert!(matches!(
            convert_to_vtt(SubtitleFormat::Srt, many.as_bytes()),
            Err(SubtitleError::TooManyCues { .. })
        ));
    }

    #[test]
    fn sidecar_detection_matches_stem_and_language_suffix() {
        let media = PathBuf::from("/downloads/show/episode1.mp4");
        let candidates = vec![
            PathBuf::from("/downloads/show/episode1.srt"),
            PathBuf::from("/downloads/show/episode1.en.vtt"),
            PathBuf::from("/downloads/show/episode1.pt-BR.ass"),
            PathBuf::from("/downloads/show/other.srt"),
            PathBuf::from("/downloads/else/episode1.srt"),
            PathBuf::from("/downloads/show/episode10.srt"),
        ];
        let tracks = detect_sidecar_subtitles(&media, candidates);
        assert_eq!(tracks.len(), 3);
        let mut iter = tracks.iter();
        let first = iter.next().expect("first track");
        assert_eq!(first.path, PathBuf::from("/downloads/show/episode1.en.vtt"));
        assert_eq!(first.language.as_deref(), Some("en"));
        let second = iter.next().expect("second track");
        assert_eq!(
            second.path,
            PathBuf::from("/downloads/show/episode1.pt-BR.ass")
        );
        assert_eq!(second.language.as_deref(), Some("pt-br"));
        let third = iter.next().expect("third track");
        assert_eq!(third.path, PathBuf::from("/downloads/show/episode1.srt"));
        assert!(third.language.is_none());
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_never_panic_and_success_is_bounded(data in proptest::collection::vec(any::<u8>(), 0..4096)) {
            for format in [SubtitleFormat::Srt, SubtitleFormat::Vtt, SubtitleFormat::Ass] {
                if let Ok(vtt) = convert_to_vtt(format, &data) {
                    prop_assert!(vtt.starts_with("WEBVTT"));
                    prop_assert!(vtt.len() <= MAX_SUBTITLE_OUTPUT_BYTES);
                    prop_assert!(!vtt.contains('\0'));
                }
            }
        }
    }
}
