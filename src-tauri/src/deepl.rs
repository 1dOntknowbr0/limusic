//! Lyric translation through DeepL (Spanish by default).
//!
//! Only runs when the user has pasted a DeepL API key in Settings ▸ Playback ▸ Lyrics
//! (`deepl_key`); without one this module does nothing. A song whose source already sent its own
//! translation (Netease) is left alone.
//!
//! What it costs: DeepL Free allows 500 000 characters a month. A song is translated once and the
//! result is kept in `translation_cache`, so playing it again spends nothing. Within a song each
//! distinct line is sent once, so a repeated chorus is billed once. Lines with no letters ("♪")
//! are not sent. A line DeepL detects as already being in the target language gets no translation.
//!
//! When DeepL refuses (bad key, quota used up, no network), translation pauses for ten minutes
//! instead of failing again on every song, and the lyrics show as they always did.

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::LazyLock;
use std::time::Duration;

use serde::Deserialize;

use crate::lyrics::Lyrics;
use crate::state::AppState;

/// Texts per request. The request body itself must stay under DeepL's 128 KiB.
const BATCH_MAX_TEXTS: usize = 40;
const BATCH_MAX_BYTES: usize = 100 * 1024;
const PAUSE_SECS: i64 = 600;

static PAUSED_UNTIL: AtomicI64 = AtomicI64::new(0);
/// One translation at a time: the lyrics view, theater mode and the mini player can all ask for
/// the same song at once, and without this each would pay DeepL for it.
static GATE: LazyLock<tokio::sync::Mutex<()>> = LazyLock::new(|| tokio::sync::Mutex::new(()));

#[derive(Deserialize)]
struct Response {
    translations: Vec<Item>,
}

#[derive(Deserialize)]
struct Item {
    text: String,
    #[serde(default)]
    detected_source_language: String,
}

/// Free keys end in `:fx` and live on a different host from Pro keys.
fn endpoint(key: &str) -> &'static str {
    if key.ends_with(":fx") {
        "https://api-free.deepl.com/v2/translate"
    } else {
        "https://api.deepl.com/v2/translate"
    }
}

/// FNV-1a over the lines, so a cached translation is dropped when the song's lyrics change
/// (another source picked, a nudge to the text) instead of landing on the wrong lines.
fn fingerprint(lyrics: &Lyrics) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for line in &lyrics.lines {
        for b in line.text.bytes().chain(std::iter::once(0u8)) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    format!("{h:016x}")
}

fn translatable(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

fn apply(lyrics: &mut Lyrics, per_line: &[Option<String>]) {
    if per_line.len() != lyrics.lines.len() {
        return;
    }
    for (line, t) in lyrics.lines.iter_mut().zip(per_line) {
        line.translation = t.clone();
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Put a translation under each line of `lyrics`, from the cache or from DeepL.
pub async fn fill(state: &AppState, video_id: &str, lyrics: &mut Lyrics) {
    if lyrics.instrumental
        || lyrics.lines.is_empty()
        || lyrics.lines.iter().any(|l| l.translation.is_some())
    {
        return;
    }
    let key = match state.db.get_setting("deepl_key") {
        Some(k) if !k.trim().is_empty() => k.trim().to_owned(),
        _ => return,
    };
    let lang = state
        .db
        .get_setting("deepl_lang")
        .map(|l| l.trim().to_uppercase())
        .filter(|l| !l.is_empty())
        .unwrap_or_else(|| "ES".into());
    let fp = fingerprint(lyrics);

    if let Some(cached) = state.db.get_translation(video_id, &lang, &fp) {
        apply(lyrics, &cached);
        return;
    }
    if now_secs() < PAUSED_UNTIL.load(Ordering::Relaxed) {
        return;
    }
    let _turn = GATE.lock().await;
    // Another caller may have finished this song while we waited for the gate.
    if let Some(cached) = state.db.get_translation(video_id, &lang, &fp) {
        apply(lyrics, &cached);
        return;
    }

    let mut wanted: Vec<String> = Vec::new();
    for line in &lyrics.lines {
        let t = line.text.trim();
        if translatable(t) && !wanted.iter().any(|w| w == t) {
            wanted.push(t.to_owned());
        }
    }
    if wanted.is_empty() {
        return;
    }
    match translate(&key, &lang, &wanted).await {
        Ok(map) => {
            let per_line: Vec<Option<String>> =
                lyrics.lines.iter().map(|l| map.get(l.text.trim()).cloned()).collect();
            state.db.put_translation(video_id, &lang, &fp, &per_line);
            apply(lyrics, &per_line);
        }
        Err(e) => {
            eprintln!("[deepl] {e}; translation paused for {PAUSE_SECS}s");
            PAUSED_UNTIL.store(now_secs() + PAUSE_SECS, Ordering::Relaxed);
        }
    }
}

/// `text → translation` for every text DeepL translated. Texts it found already in the target
/// language, or returned unchanged, are left out.
async fn translate(
    key: &str,
    lang: &str,
    wanted: &[String],
) -> Result<HashMap<String, String>, String> {
    let target_base = lang.split('-').next().unwrap_or(lang);
    let mut out = HashMap::new();
    let mut i = 0;
    while i < wanted.len() {
        let mut j = i;
        let mut bytes = 0;
        while j < wanted.len()
            && j - i < BATCH_MAX_TEXTS
            && bytes + wanted[j].len() <= BATCH_MAX_BYTES
        {
            bytes += wanted[j].len();
            j += 1;
        }
        if j == i {
            j = i + 1;
        }
        let chunk = &wanted[i..j];
        let body = serde_json::to_vec(&serde_json::json!({ "text": chunk, "target_lang": lang }))
            .map_err(|e| e.to_string())?;
        let resp = crate::http::client()
            .post(endpoint(key))
            .header("Authorization", format!("DeepL-Auth-Key {key}"))
            .header("Content-Type", "application/json")
            .timeout(Duration::from_secs(10))
            .body(body)
            .send()
            .await
            .map_err(|e| e.to_string())?;
        let status = resp.status();
        if !status.is_success() {
            // 403: bad key. 456: this month's characters are used up. Neither is worth a retry.
            return Err(format!("DeepL answered {status}"));
        }
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        let parsed: Response = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if parsed.translations.len() != chunk.len() {
            return Err("DeepL answered with a different number of texts".into());
        }
        for (src, item) in chunk.iter().zip(parsed.translations) {
            let same_language = item.detected_source_language.eq_ignore_ascii_case(target_base);
            let unchanged = item.text.trim().eq_ignore_ascii_case(src.trim());
            if same_language || unchanged || item.text.trim().is_empty() {
                continue;
            }
            out.insert(src.clone(), item.text);
        }
        i = j;
    }
    Ok(out)
}
