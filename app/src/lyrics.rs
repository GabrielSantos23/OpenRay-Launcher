use crate::http;
use crate::theme;
use base64::Engine;
use egui::{pos2, vec2, Rect, Ui};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::VecDeque;
use std::io::Read;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const KEPT: usize = 8;
const RETRY: Duration = Duration::from_secs(60);
const DURATION_SLACK: i64 = 3000;
const GAP: u32 = 4000;
const LAST_LINE: u32 = 5000;
const FONT: f32 = 16.0;
const LINE_GAP: f32 = 8.0;
const SCROLL: f32 = 500.0;
const LEAD: u32 = 200;
const STAGGER: f32 = 45.0;
const SOFT_EDGE: f32 = 14.0;
const LIFT: f32 = 1.5;
const IDLE: f32 = 0.32;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    BiniLyrics,
    Unison,
    KuGou,
    NetEase,
    QqMusic,
    LrcLib,
}

impl Source {
    pub const ALL: [Source; 6] = [Source::BiniLyrics, Source::Unison, Source::KuGou, Source::NetEase, Source::QqMusic, Source::LrcLib];

    pub fn title(self) -> &'static str {
        match self {
            Source::BiniLyrics => "BiniLyrics",
            Source::Unison => "Unison",
            Source::KuGou => "KuGou",
            Source::NetEase => "NetEase Cloud Music",
            Source::QqMusic => "QQ Music",
            Source::LrcLib => "LRCLIB",
        }
    }

    pub fn timing(self) -> &'static str {
        match self {
            Source::BiniLyrics | Source::Unison => "Syllable by syllable",
            Source::KuGou | Source::NetEase | Source::LrcLib => "Word by word",
            Source::QqMusic => "Line by line",
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Choice {
    pub source: Source,
    pub on: bool,
}

pub fn default_choices() -> Vec<Choice> {
    Source::ALL.map(|source| Choice { source, on: source != Source::NetEase }).to_vec()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub start: u32,
    pub end: u32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub start: u32,
    pub end: u32,
    pub text: String,
    pub words: Vec<Word>,
}

impl Line {
    fn plain(start: u32, end: u32, text: &str) -> Self {
        Self { start, end, text: text.split_whitespace().collect::<Vec<_>>().join(" "), words: Vec::new() }
    }

    fn timed(mut words: Vec<Word>) -> Option<Self> {
        words.retain(|w| !w.text.is_empty());
        if let Some(first) = words.first_mut() {
            first.text = first.text.trim_start().to_owned();
        }
        if let Some(last) = words.last_mut() {
            last.text = last.text.trim_end().to_owned();
        }
        let text: String = words.iter().map(|w| w.text.as_str()).collect();
        let (start, end) = (words.first()?.start, words.iter().map(|w| w.end).max()?);
        (!text.trim().is_empty()).then_some(Self { start, end, text, words })
    }
}

#[derive(Clone, Debug)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub duration: Option<u32>,
}

impl Track {
    fn key(&self) -> String {
        format!("{}\n{}", self.title, self.artist)
    }

    fn bare_title(&self) -> String {
        static EXTRA: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*[\(\[][^\)\]]*[\)\]]").unwrap());
        let title = self.title.split(" - ").next().unwrap_or_default();
        let bare = EXTRA.replace_all(title, "").trim().to_owned();
        if bare.is_empty() { self.title.clone() } else { bare }
    }

    fn main_artist(&self) -> &str {
        self.artist.split([',', ';', '•']).next().unwrap_or_default().split(" & ").next().unwrap_or_default().trim()
    }

    fn matches(&self, title: &str, artist: &str, duration: Option<i64>) -> bool {
        let found = plain_key(title);
        let same_title = !found.is_empty() && (found == plain_key(&self.title) || found == plain_key(&self.bare_title()));
        same_title && plain_key(artist).contains(&plain_key(self.main_artist())) && self.lasts(duration)
    }

    fn lasts(&self, duration: Option<i64>) -> bool {
        self.duration.zip(duration).is_none_or(|(a, b)| (a as i64 - b).abs() <= DURATION_SLACK)
    }
}

fn plain_key(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn clock_ms(text: &str) -> Option<u32> {
    let seconds = text.trim().trim_end_matches('s').split(':').try_fold(0.0, |sum, part| part.parse::<f64>().ok().map(|v| sum * 60.0 + v))?;
    (seconds >= 0.0).then_some((seconds * 1000.0).round() as u32)
}

fn unescape(text: &str) -> String {
    text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&#39;", "'").replace("&amp;", "&")
}

fn parse_ttml(raw: &str) -> Vec<Line> {
    static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<p\b([^>]*)>(.*?)</p>").unwrap());
    static PIECE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)<(/?)([\w:]+)([^>]*?)(/?)>|([^<]+)").unwrap());
    static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"([\w:]+)="([^"]*)""#).unwrap());
    let attribute = |tag: &str, name: &str| ATTRIBUTE.captures_iter(tag).find(|c| c[1].rsplit(':').next() == Some(name)).map(|c| c[2].to_owned());
    let times = |tag: &str| attribute(tag, "begin").and_then(|t| clock_ms(&t)).zip(attribute(tag, "end").and_then(|t| clock_ms(&t)));
    let mut lines = Vec::new();
    for line in LINE.captures_iter(raw) {
        let mut open: Vec<(bool, Option<(u32, u32)>)> = Vec::new();
        let mut words: Vec<Word> = Vec::new();
        let mut bare = String::new();
        for piece in PIECE.captures_iter(&line[2]) {
            if let Some(text) = piece.get(5) {
                let text = unescape(text.as_str());
                let (skipped, time) = open.last().copied().unwrap_or((false, None));
                match (time, words.last_mut()) {
                    _ if skipped => {}
                    (Some((start, end)), _) if !text.trim().is_empty() => words.push(Word { start, end, text }),
                    (_, Some(last)) if text.starts_with(char::is_whitespace) => {
                        if !last.text.ends_with(' ') {
                            last.text.push(' ');
                        }
                    }
                    _ => bare.push_str(&text),
                }
            } else if &piece[1] == "/" {
                open.pop();
            } else if &piece[2] == "br" {
                bare.push(' ');
            } else if piece[4].is_empty() {
                let skipped = open.last().is_some_and(|o| o.0) || attribute(&piece[3], "role").is_some_and(|r| r.starts_with("x-"));
                open.push((skipped, times(&piece[3])));
            }
        }
        if let Some(timed) = Line::timed(words) {
            lines.push(timed);
        } else if let (Some((start, end)), false) = (times(&line[1]), bare.trim().is_empty()) {
            lines.push(Line::plain(start, end, &bare));
        }
    }
    lines
}

fn parse_lrc(raw: &str) -> Vec<Line> {
    static STAMP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\s*\[(\d+:\d+(?:\.\d+)?)\]").unwrap());
    let mut stamped: Vec<(u32, String)> = Vec::new();
    for line in raw.lines() {
        let (mut rest, mut times) = (line, Vec::new());
        while let Some(stamp) = STAMP.captures(rest) {
            times.extend(clock_ms(&stamp[1]));
            rest = &rest[stamp[0].len()..];
        }
        stamped.extend(times.into_iter().map(|t| (t, rest.trim().to_owned())));
    }
    stamped.sort_by_key(|s| s.0);
    let mut lines = Vec::new();
    for (i, (start, text)) in stamped.iter().enumerate().filter(|(_, s)| !s.1.is_empty()) {
        let longest = start + LAST_LINE.max(text.chars().count() as u32 * 120);
        let next = stamped.get(i + 1).map_or(longest, |s| s.0);
        lines.push(Line::plain(*start, next.min(longest), text));
    }
    lines
}

fn parse_words(raw: &str, piece: &Regex, relative: bool) -> Vec<Line> {
    static HEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d+),\d+\]").unwrap());
    let read = |line: &str| {
        let head = HEAD.captures(line)?;
        let origin: u32 = if relative { head[1].parse().ok()? } else { 0 };
        let words = piece.captures_iter(&line[head[0].len()..]).filter_map(|w| {
            let start = origin.checked_add(w[1].parse().ok()?)?;
            Some(Word { start, end: start.checked_add(w[2].parse().ok()?)?, text: w[3].to_owned() })
        });
        Line::timed(words.collect())
    };
    raw.lines().filter_map(|line| read(line.trim())).collect()
}

fn parse_krc(raw: &str) -> Vec<Line> {
    static PIECE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<(\d+),(\d+),\d+>([^<]*)").unwrap());
    parse_words(raw, &PIECE, true)
}

fn parse_yrc(raw: &str) -> Vec<Line> {
    static PIECE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\((\d+),(\d+),\d+\)([^(]*(?:\([^\d(][^(]*)*)").unwrap());
    parse_words(raw, &PIECE, false)
}

fn yaml_text(raw: &str) -> String {
    let raw = raw.trim();
    if let Some(quoted) = raw.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        return quoted.replace("''", "'");
    }
    if raw.starts_with('"') {
        return serde_json::from_str(raw).unwrap_or_else(|_| raw.trim_matches('"').to_owned());
    }
    raw.to_owned()
}

#[derive(Default)]
struct Draft {
    text: String,
    start: u32,
    end: u32,
    words: Vec<Word>,
}

impl Draft {
    fn finish(mut self) -> Option<Line> {
        let mut next = self.end;
        for word in self.words.iter_mut().rev() {
            if word.end == 0 {
                word.end = next.max(word.start);
            }
            next = word.start;
        }
        Line::timed(self.words).or_else(|| (!self.text.trim().is_empty()).then(|| Line::plain(self.start, self.end, &self.text)))
    }
}

fn parse_lyricsfile(raw: &str) -> Vec<Line> {
    let mut lines = Vec::new();
    let mut draft = Draft::default();
    let mut inside = false;
    for row in raw.lines() {
        if !row.starts_with([' ', '-']) {
            inside = row.trim_end() == "lines:";
        } else if !inside {
        } else if let Some(text) = row.strip_prefix("- text:") {
            lines.extend(std::mem::take(&mut draft).finish());
            draft.text = yaml_text(text);
        } else if let Some(text) = row.strip_prefix("  - text:") {
            draft.words.push(Word { start: 0, end: 0, text: yaml_text(text) });
        } else if let Some((key, Ok(ms))) = row.split_once(':').map(|(k, v)| (k, v.trim().parse::<u32>())) {
            match (key, draft.words.last_mut()) {
                ("    start_ms", Some(word)) => word.start = ms,
                ("    end_ms", Some(word)) => word.end = ms,
                ("  start_ms", _) => draft.start = ms,
                ("  end_ms", _) => draft.end = ms,
                _ => {}
            }
        }
    }
    lines.extend(draft.finish());
    lines
}

fn drop_credits(lines: Vec<Line>, track: &Track) -> Vec<Line> {
    static CREDIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)：|^(lyrics|composed|produced|written|arranged|music) by\b").unwrap());
    let (title, artist) = (plain_key(&track.bare_title()), plain_key(track.main_artist()));
    let credit = |line: &Line| {
        let key = plain_key(&line.text);
        CREDIT.is_match(&line.text) || (line.start < 15_000 && line.text.contains(" - ") && key.contains(&title) && key.contains(&artist))
    };
    lines.into_iter().filter(|l| !credit(l)).collect()
}

fn with_gaps(lines: Vec<Line>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::with_capacity(lines.len());
    let mut quiet_from = 0;
    for line in lines {
        if line.start.saturating_sub(quiet_from) >= GAP {
            out.push(Line::plain(quiet_from, line.start, ""));
        }
        quiet_from = quiet_from.max(line.end);
        out.push(line);
    }
    out
}

fn by_word(lines: &[Line]) -> bool {
    lines.iter().any(|l| l.words.len() > 1)
}

fn ask(url: &str, query: &[(&str, &str)], referer: &str) -> Result<Option<Vec<u8>>, String> {
    let mut url = url::Url::parse(url).map_err(|e| e.to_string())?;
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    match http::get_from(url.as_str(), referer) {
        Ok((200..=299, body)) => Ok(Some(body)),
        Ok((404, _)) | Err(http::Failure::Status(404)) => Ok(None),
        Ok((status, _)) | Err(http::Failure::Status(status)) => Err(format!("status {status}")),
        Err(http::Failure::Offline) => Err("offline".into()),
        Err(http::Failure::Body(e)) => Err(e.to_string()),
    }
}

fn ask_json(url: &str, query: &[(&str, &str)], referer: &str) -> Result<Value, String> {
    ask(url, query, referer)?.map_or(Ok(Value::Null), |body| serde_json::from_slice(&body).map_err(|e| e.to_string()))
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn string(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn names(value: &Value) -> String {
    list(value).iter().map(|a| string(&a["name"])).collect::<Vec<_>>().join(", ")
}

fn fetch(source: Source, track: &Track) -> Result<Vec<Line>, String> {
    let title = track.bare_title();
    let artist = track.main_artist();
    let words = format!("{title} {artist}");
    let seconds = track.duration.map(|d| ((d + 500) / 1000).to_string());
    let with_duration = |name: &'static str| -> Vec<(&str, &str)> {
        let base = [(name, title.as_str()), ("artist", artist)];
        base.into_iter().chain(seconds.as_deref().map(|s| ("duration", s))).collect()
    };
    let lines = match source {
        Source::BiniLyrics => {
            let found = ask_json("https://lrc.red/api/v1", &with_duration("track"), "")?;
            let mut hits: Vec<&Value> = list(&found["results"]).iter().filter(|h| track.matches(string(&h["track_name"]), string(&h["artist_name"]), h["duration"].as_f64().map(|s| (s * 1000.0) as i64))).collect();
            hits.sort_by_key(|h| h["timing_type"] != "word");
            let Some(url) = hits.first().and_then(|h| h["lyricsUrl"].as_str()).filter(|u| u.starts_with("https://")) else { return Ok(Vec::new()) };
            parse_ttml(&String::from_utf8_lossy(&ask(url, &[], "")?.unwrap_or_default()))
        }
        Source::Unison => {
            let found = ask_json("https://unison.betterlyrics.org/lyrics", &with_duration("song"), "")?;
            if !track.matches(string(&found["data"]["song"]), string(&found["data"]["artist"]), None) {
                return Ok(Vec::new());
            }
            let text = string(&found["data"]["lyrics"]);
            if text.trim_start().starts_with('<') { parse_ttml(text) } else { parse_lrc(text) }
        }
        Source::KuGou => {
            let ms = track.duration.unwrap_or_default().to_string();
            let keyword = format!("{artist} - {title}");
            let found = ask_json("https://lyrics.kugou.com/search", &[("ver", "1"), ("man", "yes"), ("client", "pc"), ("keyword", &keyword), ("duration", &ms)], "")?;
            let Some(hit) = list(&found["candidates"]).iter().find(|h| track.matches(string(&h["song"]), string(&h["singer"]), h["duration"].as_i64())) else { return Ok(Vec::new()) };
            let query = [("ver", "1"), ("client", "pc"), ("id", string(&hit["id"])), ("accesskey", string(&hit["accesskey"])), ("fmt", "krc"), ("charset", "utf8")];
            parse_krc(&unpack_krc(string(&ask_json("https://lyrics.kugou.com/download", &query, "")?["content"]))?)
        }
        Source::NetEase => {
            let site = "https://music.163.com";
            let found = ask_json("https://music.163.com/api/cloudsearch/pc", &[("s", &words), ("type", "1"), ("limit", "10")], site)?;
            let Some(id) = list(&found["result"]["songs"]).iter().find(|s| track.matches(string(&s["name"]), &names(&s["ar"]), s["dt"].as_i64())).and_then(|s| s["id"].as_u64()) else { return Ok(Vec::new()) };
            let found = ask_json("https://music.163.com/api/song/lyric/v1", &[("id", &id.to_string()), ("lv", "-1"), ("tv", "-1"), ("rv", "-1"), ("yv", "-1")], site)?;
            let timed = parse_yrc(string(&found["yrc"]["lyric"]));
            if timed.is_empty() { parse_lrc(string(&found["lrc"]["lyric"])) } else { timed }
        }
        Source::QqMusic => {
            let site = "https://y.qq.com/";
            let found = ask_json("https://c.y.qq.com/soso/fcgi-bin/client_search_cp", &[("format", "json"), ("n", "10"), ("w", &words)], site)?;
            let Some(id) = list(&found["data"]["song"]["list"]).iter().find(|s| track.matches(string(&s["songname"]), &names(&s["singer"]), s["interval"].as_i64().map(|s| s * 1000))).map(|s| string(&s["songmid"])) else { return Ok(Vec::new()) };
            let found = ask_json("https://c.y.qq.com/lyric/fcgi-bin/fcg_query_lyric_new.fcg", &[("songmid", id), ("format", "json"), ("g_tk", "5381"), ("nobase64", "1")], site)?;
            parse_lrc(&unescape(string(&found["lyric"])))
        }
        Source::LrcLib => {
            let found = ask_json("https://lrclib.net/api/search", &[("track_name", &title), ("artist_name", artist)], "")?;
            let hits: Vec<&Value> = list(&found).iter().filter(|h| track.matches(string(&h["trackName"]), string(&h["artistName"]), h["duration"].as_f64().map(|s| (s * 1000.0) as i64))).collect();
            let timed = hits.iter().map(|h| parse_lyricsfile(string(&h["lyricsfile"]))).find(|l| by_word(l));
            timed.or_else(|| hits.iter().map(|h| parse_lrc(string(&h["syncedLyrics"]))).find(|l| !l.is_empty())).unwrap_or_default()
        }
    };
    let mut lines = drop_credits(lines, track);
    lines.sort_by_key(|l| l.start);
    Ok(with_gaps(lines))
}

fn unpack_krc(content: &str) -> Result<String, String> {
    const KEY: [u8; 16] = [64, 71, 97, 119, 94, 50, 116, 71, 81, 54, 49, 45, 206, 210, 110, 105];
    let packed = base64::engine::general_purpose::STANDARD.decode(content).map_err(|e| e.to_string())?;
    let zipped: Vec<u8> = packed.strip_prefix(b"krc1").ok_or("not a KRC file")?.iter().zip(KEY.iter().cycle()).map(|(a, b)| a ^ b).collect();
    let mut text = String::new();
    flate2::read::ZlibDecoder::new(&zipped[..]).take(4 * 1024 * 1024).read_to_string(&mut text).map_err(|e| e.to_string())?;
    Ok(text)
}

struct Search {
    key: String,
    asked: Vec<Source>,
    found: Vec<(Source, Arc<Vec<Line>>)>,
    pending: usize,
    failed: bool,
    at: Instant,
}

static SEARCHES: Mutex<VecDeque<Search>> = Mutex::new(VecDeque::new());

fn searches() -> MutexGuard<'static, VecDeque<Search>> {
    SEARCHES.lock().unwrap_or_else(|e| e.into_inner())
}

fn best(found: &[(Source, Arc<Vec<Line>>)], order: &[Source]) -> Option<Arc<Vec<Line>>> {
    let ranked = found.iter().filter_map(|f| Some((f, order.iter().position(|o| *o == f.0)?)));
    ranked.min_by_key(|(f, place)| (!by_word(&f.1), *place)).map(|(f, _)| f.1.clone())
}

pub fn lines(ctx: &egui::Context, track: &Track, choices: &[Choice]) -> Option<Arc<Vec<Line>>> {
    let order: Vec<Source> = choices.iter().filter(|c| c.on).map(|c| c.source).collect();
    if order.is_empty() || track.title.is_empty() || track.artist.is_empty() {
        return None;
    }
    let key = track.key();
    let mut all = searches();
    if let Some(i) = all.iter().position(|s| s.key == key) {
        let search = &all[i];
        let stale = search.pending == 0 && search.failed && search.found.is_empty() && search.at.elapsed() >= RETRY;
        if !stale && order.iter().all(|s| search.asked.contains(s)) {
            return best(&search.found, &order);
        }
        all.remove(i);
    }
    if all.len() >= KEPT {
        all.pop_front();
    }
    all.push_back(Search { key: key.clone(), asked: order.clone(), found: Vec::new(), pending: order.len(), failed: false, at: Instant::now() });
    drop(all);
    for source in order {
        let (ctx, track, key) = (ctx.clone(), track.clone(), key.clone());
        std::thread::spawn(move || {
            let answer = fetch(source, &track);
            let mut all = searches();
            let Some(search) = all.iter_mut().find(|s| s.key == key) else { return };
            search.pending = search.pending.saturating_sub(1);
            match answer {
                Ok(lines) if !lines.is_empty() => search.found.push((source, Arc::new(lines))),
                Ok(_) => {}
                Err(e) => {
                    search.failed = true;
                    eprintln!("openray: lyrics from {} failed: {e}", source.title());
                }
            }
            drop(all);
            ctx.request_repaint();
        });
    }
    None
}

fn active(lines: &[Line], at: u32) -> usize {
    lines.partition_point(|l| l.start <= at).saturating_sub(1)
}

fn share(at: f32, start: u32, end: u32) -> f32 {
    ((at - start as f32) / (end.max(start + 1) - start) as f32).clamp(0.0, 1.0)
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn sung(line: &Line, at: f32) -> Vec<(usize, f32)> {
    if line.words.is_empty() {
        return vec![(line.text.chars().count(), smooth((at - line.start as f32) / 250.0))];
    }
    let mut chars = 0;
    let span = |w: &Word| {
        chars += w.text.chars().count();
        (chars, share(at, w.start, w.end))
    };
    line.words.iter().map(span).collect()
}

pub fn show(ui: &Ui, rect: Rect, lines: &[Line], at: u32, align: egui::Align, still: bool) {
    let Some(first) = lines.first() else { return };
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    let current = active(lines, (at + LEAD).max(first.start));
    let layout = |line: &Line| {
        let mut job = egui::text::LayoutJob::simple(line.text.clone(), theme::weighted(FONT, theme::SEMIBOLD), theme::FG(), rect.width());
        job.halign = align;
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let from = current.saturating_sub(3);
    let shown: Vec<_> = lines[from..lines.len().min(current + 4)].iter().map(|l| (l, layout(l))).collect();
    let here = current - from;
    let mut centers = vec![0.0; shown.len()];
    for i in 1..shown.len() {
        centers[i] = centers[i - 1] + (shown[i - 1].1.size().y + shown[i].1.size().y) / 2.0 + LINE_GAP;
    }
    let step = if here > 0 { centers[here] - centers[here - 1] } else { 0.0 };
    let since = at as f32 - lines[current].start.saturating_sub(LEAD) as f32;
    let atlas = ui.fonts(|f| f.font_image_size());
    let x = match align {
        egui::Align::Min => rect.left(),
        egui::Align::Center => rect.center().x,
        egui::Align::Max => rect.right(),
    };
    for (i, (line, galley)) in shown.iter().enumerate() {
        let delay = STAGGER * i.saturating_sub(here) as f32;
        let arrived = if still { 1.0 } else { egui::emath::easing::exponential_out(((since - delay) / SCROLL).clamp(0.0, 1.0)) };
        let y = rect.center().y + centers[i] - centers[here] + step * (1.0 - arrived);
        let edge = smooth((rect.height() / 2.0 + 6.0 - (y - rect.center().y).abs()) / (rect.height() / 2.0));
        let focus = match i {
            _ if i == here => smooth(since / 200.0),
            _ if i + 1 == here => 1.0 - smooth(since / 300.0),
            _ => 0.0,
        };
        if line.text.is_empty() {
            dots(&painter, align.align_size_within_range(34.0, rect.x_range()).min, y, share(at as f32, line.start, line.end), focus * edge);
            continue;
        }
        let spans = if i <= here { sung(line, at as f32) } else { vec![(usize::MAX, 0.0)] };
        let origin = vec2(x, y - galley.size().y / 2.0);
        let mut mesh = egui::Mesh::default();
        let mut index = 0;
        for row in &galley.rows {
            let mut extents: Vec<(f32, f32, usize)> = Vec::new();
            for glyph in &row.glyphs {
                let word = spans.partition_point(|s| s.0 <= index);
                let right = glyph.pos.x + glyph.advance_width;
                match extents.last_mut() {
                    Some(last) if last.2 == word => last.1 = right,
                    _ => extents.push((glyph.pos.x, right, word)),
                }
                index += 1;
            }
            let offset = origin + row.pos.to_vec2();
            let base = mesh.vertices.len() as u32;
            for vertex in &row.visuals.mesh.vertices {
                let place = extents.iter().rposition(|e| vertex.pos.x >= e.0 - 0.5).unwrap_or(0);
                let (lit, lift) = extents.get(place).map_or((0.0, 0.0), |&(left, right, word)| {
                    let progress = spans.get(word).map_or(0.0, |s| s.1);
                    let sweep = left + (right - left + SOFT_EDGE) * progress;
                    (((sweep - vertex.pos.x) / SOFT_EDGE).clamp(0.0, 1.0), smooth(progress * 2.0))
                });
                let raised = if still || line.words.is_empty() { 0.0 } else { LIFT * lift * focus };
                mesh.vertices.push(egui::epaint::Vertex {
                    pos: vertex.pos + offset - vec2(0.0, raised),
                    uv: pos2(vertex.uv.x / atlas[0] as f32, vertex.uv.y / atlas[1] as f32),
                    color: vertex.color.gamma_multiply((IDLE + (1.0 - IDLE) * lit * focus) * edge),
                });
            }
            mesh.indices.extend(row.visuals.mesh.indices.iter().map(|i| i + base));
        }
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn dots(painter: &egui::Painter, left: f32, y: f32, progress: f32, alpha: f32) {
    for i in 0..3 {
        let filled = (progress * 3.0 - i as f32).clamp(0.0, 1.0);
        let color = theme::FG().gamma_multiply((IDLE + (1.0 - IDLE) * filled) * alpha);
        painter.circle_filled(pos2(left + 5.0 + i as f32 * 12.0, y), 3.0 + filled, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str, artist: &str) -> Track {
        Track { title: title.into(), artist: artist.into(), duration: Some(187_000) }
    }

    fn word(start: u32, end: u32, text: &str) -> Word {
        Word { start, end, text: text.into() }
    }

    #[test]
    fn ttml_keeps_syllables_and_drops_backing_vocals() {
        let raw = r#"<tt><body><div><p begin="00:01.0" end="00:03.0" ttm:agent="v1"><span begin="1.0" end="1.5">Hyp</span><span begin="1.5" end="2.0">no</span> <span begin="2.0" end="3.0">me &amp; you</span><span ttm:role="x-bg"><span begin="2.5" end="3.0">(oh)</span></span></p>
            <p begin="00:00:09.870" end="00:00:11.322">Yeah, uh</p></div></body></tt>"#;
        let lines = parse_ttml(raw);
        assert_eq!(lines[0].words, [word(1000, 1500, "Hyp"), word(1500, 2000, "no "), word(2000, 3000, "me & you")]);
        assert_eq!((lines[0].text.as_str(), lines[0].start, lines[0].end), ("Hypno me & you", 1000, 3000));
        assert_eq!(lines[1], Line::plain(9870, 11322, "Yeah, uh"));
    }

    #[test]
    fn lrc_lines_end_where_the_next_begins() {
        let lines = parse_lrc("[ti:x]\n[00:01.00][00:20.00]chorus\n[00:03.50]verse\n[00:05.00]\n");
        assert_eq!(lines.iter().map(|l| (l.start, l.end, l.text.as_str())).collect::<Vec<_>>(), [(1000, 3500, "chorus"), (3500, 5000, "verse"), (20000, 25000, "chorus")]);
    }

    #[test]
    fn word_formats_agree() {
        let expected = [word(1000, 1300, "Why "), word(1300, 1800, "you")];
        assert_eq!(parse_krc("[id:0]\n[1000,800]<0,300,0>Why <300,500,0>you\n")[0].words, expected);
        assert_eq!(parse_yrc("{\"t\":0}\n[1000,800](1000,300,0)Why (1300,500,0)you\n")[0].words, expected);
        let file = "version: '1.0'\nlines:\n- text: Why you\n  start_ms: 1000\n  end_ms: 1800\n  words:\n  - text: 'Why '\n    start_ms: 1000\n  - text: you\n    start_ms: 1300\n- text: 'don''t'\n  start_ms: 2000\n  end_ms: 2500\nplain: x\n";
        let lines = parse_lyricsfile(file);
        assert_eq!(lines[0].words, expected);
        assert_eq!(lines[1], Line::plain(2000, 2500, "don't"));
    }

    #[test]
    fn only_the_same_recording_matches() {
        let song = track("Light Switch (feat. X)", "Charlie Puth, X");
        assert!(song.matches("Light Switch", "Charlie Puth", Some(185_000)));
        assert!(!song.matches("Light Switch (Acoustic)", "Charlie Puth", Some(186_000)));
        assert!(!song.matches("Light Switch", "Someone", Some(187_000)));
        assert!(!song.matches("Light Switch", "Charlie Puth", Some(171_000)));
    }

    #[test]
    fn credits_go_and_long_breaks_show() {
        let lines = parse_lrc("[00:00.00]Light Switch - Charlie Puth\n[00:01.00]Lyrics by：Someone\n[00:11.00]Yeah\n[00:12.00]Why");
        let lines = with_gaps(drop_credits(lines, &track("Light Switch", "Charlie Puth")));
        assert_eq!(lines.iter().map(|l| (l.start, l.text.as_str())).collect::<Vec<_>>(), [(0, ""), (11000, "Yeah"), (12000, "Why")]);
        assert_eq!((active(&lines, 0), active(&lines, 11999), active(&lines, 90000)), (0, 1, 2));
    }

    #[test]
    fn word_timing_beats_the_order() {
        let line = |words| Arc::new(vec![Line { start: 0, end: 9, text: "a b".into(), words }]);
        let timed = || line(vec![word(0, 1, "a "), word(1, 9, "b")]);
        let found = [(Source::QqMusic, line(Vec::new())), (Source::LrcLib, timed()), (Source::KuGou, timed())];
        assert!(Arc::ptr_eq(&best(&found, &[Source::QqMusic, Source::KuGou, Source::LrcLib]).unwrap(), &found[2].1));
        assert!(Arc::ptr_eq(&best(&found, &[Source::QqMusic]).unwrap(), &found[0].1));
        assert!(best(&found, &[Source::Unison]).is_none());
    }

    #[test]
    fn saved_choices_gain_new_sources_once() {
        let mut choices = vec![Choice { source: Source::LrcLib, on: false }, Choice { source: Source::LrcLib, on: true }];
        crate::store::complete(&mut choices, default_choices(), |c| c.source);
        assert_eq!(choices.len(), Source::ALL.len());
        assert_eq!(choices[0], Choice { source: Source::LrcLib, on: false });
    }

    #[test]
    #[ignore]
    fn sources_answer() {
        for (source, (title, artist, duration)) in Source::ALL.into_iter().flat_map(|s| [("Light Switch", "Charlie Puth", 187_000), ("Blinding Lights", "The Weeknd", 200_000)].map(|t| (s, t))) {
            match fetch(source, &Track { duration: Some(duration), ..track(title, artist) }) {
                Ok(lines) => println!("{source:?}: {} lines, by word {}, {:?}", lines.len(), by_word(&lines), lines.iter().find(|l| !l.text.is_empty()).map(|l| (l.start, &l.text))),
                Err(e) => println!("{source:?}: {e}"),
            }
        }
    }
}
