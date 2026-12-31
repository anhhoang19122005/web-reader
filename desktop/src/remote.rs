//! Blocking client for the Reader API on this machine. Call it from background threads only.
//! The launch token lives in memory and is only sent to the endpoint it was issued for.

use std::{
    fs::File,
    io::{Cursor, Read},
    net::IpAddr,
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use reqwest::{
    blocking::{Body, Client as Http, RequestBuilder, Response},
    header::{self, HeaderMap, HeaderValue},
    redirect, StatusCode, Url,
};
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{Map, Value};

use crate::{
    epub::{normalize_inline, Chapter},
    store::{Cache, Progress, ADMIN},
    text::Mark,
};

pub const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:8081/api";
/// Default `-Port` of reader.ps1.
const LAUNCHER_PORT: u64 = 8083;
const TOKEN_HEADER: &str = "x-reader-token";
const ACCOUNT_HEADER: &str = "x-reader-account";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The API allows 240 seconds to make one passage.
const SPEECH_TIMEOUT: Duration = Duration::from_secs(250);
const BODY_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_JSON_BYTES: usize = 32 << 20;
const MAX_AUDIO_BYTES: usize = 64 << 20;
const MAX_COVER_BYTES: usize = 20 << 20;
const MAX_BOOK_BYTES: u64 = 50 << 20;
const MAX_ERROR_BYTES: usize = 64 << 10;

#[derive(Debug)]
pub struct RemoteError {
    pub message: String,
    /// The API could not be reached or could not answer, so trying later may work.
    pub offline: bool,
}

impl From<String> for RemoteError {
    fn from(message: String) -> Self {
        Self {
            message,
            offline: false,
        }
    }
}

impl From<&str> for RemoteError {
    fn from(message: &str) -> Self {
        message.to_owned().into()
    }
}

impl From<reqwest::Error> for RemoteError {
    fn from(error: reqwest::Error) -> Self {
        // Transport details are dropped on purpose; they do not help the reader.
        let message = if error.is_timeout() {
            "Reader API phản hồi quá lâu. Hãy thử lại."
        } else {
            "Không kết nối được Reader API trên máy này. Hãy chạy Reader menu và chọn mục 8."
        };
        Self {
            message: message.into(),
            offline: true,
        }
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookSummary {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub chapter_count: u64,
    #[serde(default)]
    pub progress_percent: f64,
    #[serde(default)]
    pub has_cover: bool,
    /// RFC 3339 in UTC, so text order is time order.
    #[serde(default)]
    pub last_read_at: Option<String>,
    #[serde(default)]
    pub continue_chapter_id: Option<String>,
    #[serde(default)]
    pub continue_chapter_title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BookDetail {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub has_cover: bool,
    pub chapters: Option<Vec<ChapterSummary>>,
}

impl BookDetail {
    fn tidy(mut self) -> Self {
        self.title = normalize_inline(&self.title);
        self.author = normalize_inline(&self.author);
        let chapters = self.chapters.get_or_insert_default();
        chapters.sort_by_key(|chapter| chapter.chapter_number);
        for chapter in chapters {
            chapter.title = normalize_inline(&chapter.title);
        }
        self
    }
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterSummary {
    pub id: String,
    pub chapter_number: i64,
    pub title: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ChapterBody {
    title: String,
    /// Empty for chapters without text, such as illustrations.
    plain_text: Option<String>,
}

/// The furthest position the API knows; no chapter means the book is unread.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SavedProgress {
    pub chapter_id: Option<String>,
    pub character_position: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bookmark {
    pub id: String,
    pub chapter_id: String,
    pub character_position: usize,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub excerpt: String,
    #[serde(default)]
    pub chapter_title: String,
}

#[derive(Clone, Deserialize)]
pub struct Voice {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub provider: String,
}

#[derive(Deserialize)]
pub struct SpeechChunk {
    #[serde(rename = "chunkIndex")]
    pub index: usize,
    #[serde(rename = "startCharacter")]
    pub start: usize,
    #[serde(rename = "endCharacter")]
    pub end: usize,
    /// `male` or `female` in dialogue mode.
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub speaker: String,
}

/// What to say and how; the API caches audio by exactly these values.
pub struct SpeechRequest<'a> {
    pub chapter: &'a str,
    pub chunk: usize,
    pub voice: &'a str,
    pub rate: f64,
    pub pitch: f64,
    pub dialogue: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Speech {
    audio_url: String,
    #[serde(default)]
    marks: Vec<Mark>,
}

#[derive(Deserialize)]
struct SavedPreferences {
    preferences: Option<Map<String, Value>>,
}

#[derive(Deserialize)]
struct Account {
    username: String,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct ApiError {
    code: String,
    message: String,
}

/// Endpoint and token handed over by Reader menu. Deliberately not `Debug`.
#[derive(Clone, Default)]
pub struct Launch {
    endpoint: Option<Url>,
    token: Option<HeaderValue>,
}

impl Launch {
    pub fn new(endpoint: Option<String>, token: Option<String>) -> Result<Self, String> {
        let endpoint = endpoint
            .filter(|value| !value.trim().is_empty())
            .map(|value| normalize_endpoint(&value))
            .transpose()?;
        let token = token
            .filter(|value| !value.is_empty())
            .map(|value| {
                let mut value = HeaderValue::from_str(&value).map_err(|_| {
                    "Mã khởi chạy không hợp lệ. Hãy mở lại ứng dụng bằng mục 8 trong Reader menu."
                        .to_owned()
                })?;
                value.set_sensitive(true);
                Ok::<_, String>(value)
            })
            .transpose()?;
        Ok(Self { endpoint, token })
    }

    /// Finds the API that reader.ps1 already runs, from the files it keeps in `work`.
    pub fn running(work: &Path) -> Option<Self> {
        let read = |name: &str| -> Option<Value> {
            let text = std::fs::read_to_string(work.join(name)).ok()?;
            serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
        };
        let token = read("credentials.json")?["apiToken"].as_str()?.to_owned();
        let port = |name, key: &str| read(name)?[key].as_u64();
        let ports = [
            port("state.json", "port"),
            port("web-state.json", "apiPort"),
            Some(LAUNCHER_PORT),
        ];
        let http = Http::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .timeout(Duration::from_secs(2))
            .build()
            .ok()?;
        ports.into_iter().flatten().find_map(|port| {
            let endpoint = format!("http://127.0.0.1:{port}/api");
            let launch = Self::new(Some(endpoint.clone()), Some(token.clone())).ok()?;
            let request = http.get(format!("{endpoint}/health"));
            let request = request.header(TOKEN_HEADER, launch.token.clone()?);
            let health = request.send().ok()?.text().ok()?;
            let health: Value = serde_json::from_str(&health).ok()?;
            (health["status"] == "UP").then_some(launch)
        })
    }

    pub fn endpoint(&self) -> Option<&Url> {
        self.endpoint.as_ref()
    }

    fn token_for(&self, endpoint: &Url) -> Option<HeaderValue> {
        if self.endpoint.as_ref() == Some(endpoint) {
            self.token.clone()
        } else {
            None
        }
    }
}

#[derive(Clone)]
pub struct Client {
    http: Http,
    endpoint: Url,
    token: Option<HeaderValue>,
    cache: Cache,
    /// The latest answer came from the offline cache.
    offline: Arc<AtomicBool>,
}

impl Client {
    /// `endpoint` must come from [`normalize_endpoint`]; `cache` must belong to `account`.
    pub fn new(
        endpoint: Url,
        launch: &Launch,
        account: &str,
        cache: Cache,
    ) -> Result<Self, RemoteError> {
        let token = launch.token_for(&endpoint);
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
        if let Some(token) = &token {
            headers.insert(TOKEN_HEADER, token.clone());
        }
        if account != ADMIN {
            let account = HeaderValue::from_str(account).map_err(|_| "Tài khoản không hợp lệ.")?;
            headers.insert(ACCOUNT_HEADER, account);
        }
        let http = Http::builder()
            .user_agent("reader-desktop")
            .default_headers(headers)
            .no_proxy()
            .redirect(redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()?;
        Ok(Self {
            http,
            endpoint,
            token,
            cache,
            offline: Arc::default(),
        })
    }

    pub fn is_offline(&self) -> bool {
        self.offline.load(Ordering::Relaxed)
    }

    pub fn books(&self) -> Result<Vec<BookSummary>, RemoteError> {
        let mut books = self
            .get_saved::<Option<Vec<BookSummary>>>("/books")?
            .unwrap_or_default();
        for book in &mut books {
            book.title = normalize_inline(&book.title);
            book.author = normalize_inline(&book.author);
        }
        Ok(books)
    }

    pub fn book(&self, id: &str) -> Result<BookDetail, RemoteError> {
        self.get_saved(&format!("/books/{}", checked_id(id)?))
            .map(BookDetail::tidy)
    }

    /// Books with chapters that can be read without a connection.
    pub fn saved_books(&self) -> Vec<(BookDetail, Vec<usize>)> {
        let mut books: Vec<(BookDetail, Vec<usize>)> = Vec::new();
        for (id, chapter) in self.cache.chapters() {
            if !books.iter().any(|(book, _)| book.id == id) {
                let saved = self.cache.get(&format!("/books/{id}"));
                let Some(book) = saved.and_then(|body| parse::<BookDetail>(&body).ok()) else {
                    continue;
                };
                books.push((book.tidy(), Vec::new()));
            }
            for (book, saved) in books.iter_mut().filter(|(book, _)| book.id == id) {
                let chapters = book.chapters.iter().flatten();
                saved.extend(
                    chapters
                        .enumerate()
                        .find(|c| c.1.id == chapter)
                        .map(|c| c.0),
                );
                saved.sort_unstable();
            }
        }
        books
    }

    pub fn chapter(&self, book: &str, chapter: &str) -> Result<Chapter, RemoteError> {
        let body: ChapterBody = self.get_saved(&format!(
            "/books/{}/chapters/{}",
            checked_id(book)?,
            checked_id(chapter)?
        ))?;
        Ok(Chapter::from_plain_text(
            &body.title,
            &body.plain_text.unwrap_or_default(),
        ))
    }

    pub fn cover(&self, book: &str) -> Result<Vec<u8>, RemoteError> {
        let url = self.url(&format!("/books/{}/cover", checked_id(book)?))?;
        self.send(self.http.get(url), MAX_COVER_BYTES)
    }

    pub fn delete_book(&self, id: &str) -> Result<(), RemoteError> {
        self.delete(&format!("/books/{}", checked_id(id)?))
    }

    pub fn restore_book(&self, id: &str) -> Result<(), RemoteError> {
        let url = self.url(&format!("/books/{}/restore", checked_id(id)?))?;
        self.send(self.http.post(url), MAX_JSON_BYTES).map(drop)
    }

    /// Uploads an EPUB or PDF; `sent` runs once the API has the whole file and starts parsing it.
    pub fn upload(
        &self,
        path: &Path,
        sent: impl FnOnce() + Send + 'static,
    ) -> Result<(), RemoteError> {
        let extension = path
            .extension()
            .map(|extension| extension.to_string_lossy().to_lowercase())
            .filter(|extension| matches!(extension.as_str(), "epub" | "pdf"))
            .ok_or("Chỉ hỗ trợ tệp EPUB hoặc PDF.")?;
        let unreadable = |_| RemoteError::from("Không thể đọc tệp này.");
        let file = File::open(path).map_err(unreadable)?;
        let size = file.metadata().map_err(unreadable)?.len();
        if size == 0 || size > MAX_BOOK_BYTES {
            return Err("Tệp phải có nội dung và không vượt quá 50 MB.".into());
        }
        // The API only uses the extension, so the real name needs no quoting rules here.
        let head = format!(
            "--{BOUNDARY}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"book.{extension}\"\r\n\r\n"
        );
        let tail = format!("\r\n--{BOUNDARY}--\r\n");
        let length = head.len() as u64 + size + tail.len() as u64;
        let content = Cursor::new(head)
            .chain(file.take(size))
            .chain(Cursor::new(tail));
        let body = Body::sized(
            Sending {
                content,
                left: length,
                sent: Some(sent),
            },
            length,
        );
        let request = self
            .http
            .post(self.url("/books/upload")?)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={BOUNDARY}"),
            )
            .timeout(SPEECH_TIMEOUT)
            .body(body);
        self.send(request, MAX_JSON_BYTES).map(drop)
    }

    pub fn progress(&self, book: &str) -> Result<SavedProgress, RemoteError> {
        self.get_saved(&format!("/reader/progress/{}", checked_id(book)?))
    }

    pub fn save_progress(&self, book: &str, progress: &Progress) -> Result<(), RemoteError> {
        let url = self.url(&format!("/reader/progress/{}", checked_id(book)?))?;
        let body = serde_json::json!({
            "chapterId": progress.chapter_id, "characterPosition": progress.character_position,
        });
        self.send(json_body(self.http.put(url), &body), MAX_JSON_BYTES)
            .map(drop)
    }

    pub fn bookmarks(&self, book: &str) -> Result<Vec<Bookmark>, RemoteError> {
        self.get(&format!("/reader/bookmarks/{}", checked_id(book)?))
    }

    pub fn add_bookmark(&self, book: &str, chapter: &str, at: usize) -> Result<(), RemoteError> {
        let url = self.url(&format!("/reader/bookmarks/{}", checked_id(book)?))?;
        let body = serde_json::json!({ "chapterId": chapter, "characterPosition": at });
        self.send(json_body(self.http.post(url), &body), MAX_JSON_BYTES)
            .map(drop)
    }

    pub fn delete_bookmark(&self, book: &str, id: &str) -> Result<(), RemoteError> {
        self.delete(&format!(
            "/reader/bookmarks/{}/{}",
            checked_id(book)?,
            checked_id(id)?
        ))
    }

    /// `None` when this account never saved preferences.
    pub fn preferences(&self) -> Result<Option<Map<String, Value>>, RemoteError> {
        Ok(self
            .get::<SavedPreferences>("/reader/preferences")?
            .preferences)
    }

    pub fn save_preferences(&self, changes: &Map<String, Value>) -> Result<(), RemoteError> {
        let url = self.url("/reader/preferences")?;
        let body = Value::Object(changes.clone());
        self.send(json_body(self.http.patch(url), &body), MAX_JSON_BYTES)
            .map(drop)
    }

    pub fn accounts(&self) -> Result<Vec<String>, RemoteError> {
        let accounts: Vec<Account> = self.get("/reader/accounts")?;
        Ok(accounts
            .into_iter()
            .map(|account| account.username)
            .collect())
    }

    pub fn create_account(&self, name: &str, password: &str) -> Result<(), RemoteError> {
        self.credentials("/reader/accounts", name, password)
            .map(drop)
    }

    /// Returns the account name exactly as the API stores it.
    pub fn sign_in(&self, name: &str, password: &str) -> Result<String, RemoteError> {
        Ok(self
            .credentials("/reader/authenticate", name, password)?
            .username)
    }

    fn credentials(&self, path: &str, name: &str, password: &str) -> Result<Account, RemoteError> {
        let body = serde_json::json!({ "username": name, "password": password });
        parse(&self.send(
            json_body(self.http.post(self.url(path)?), &body),
            MAX_JSON_BYTES,
        )?)
    }

    pub fn voices(&self) -> Result<Vec<Voice>, RemoteError> {
        self.get("/tts/voices")
    }

    pub fn speech_chunks(
        &self,
        chapter: &str,
        dialogue: bool,
    ) -> Result<Vec<SpeechChunk>, RemoteError> {
        let mode = if dialogue { "?mode=dialogue-v1" } else { "" };
        self.get(&format!("/tts/chunks/{}{mode}", checked_id(chapter)?))
    }

    /// Makes one passage, or reuses the server's cached copy, and returns the audio file.
    pub fn speech(&self, speech: &SpeechRequest) -> Result<(Vec<u8>, Vec<Mark>), RemoteError> {
        let mut body = serde_json::json!({
            "chapterId": speech.chapter, "chunkIndex": speech.chunk, "voiceId": speech.voice,
            "speakingRate": speech.rate, "pitch": speech.pitch, "volume": 1,
        });
        if speech.dialogue {
            body["mode"] = "dialogue-v1".into();
        }
        let request =
            json_body(self.http.post(self.url("/tts/generate")?), &body).timeout(SPEECH_TIMEOUT);
        let speech: Speech = parse(&self.send(request, MAX_JSON_BYTES)?)?;
        if !speech.audio_url.starts_with("/tts/audio/") {
            return Err("Reader API trả về địa chỉ âm thanh không hợp lệ.".into());
        }
        let audio = self.send(self.http.get(self.url(&speech.audio_url)?), MAX_AUDIO_BYTES)?;
        Ok((audio, speech.marks))
    }

    fn url(&self, path: &str) -> Result<Url, RemoteError> {
        Url::parse(&format!("{}{path}", self.endpoint))
            .map_err(|_| "Địa chỉ API không hợp lệ.".into())
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, RemoteError> {
        parse(&self.send(self.http.get(self.url(path)?), MAX_JSON_BYTES)?)
    }

    /// Like `get`, but keeps a copy and falls back to it while the API is unavailable.
    fn get_saved<T: DeserializeOwned>(&self, path: &str) -> Result<T, RemoteError> {
        match self.send(self.http.get(self.url(path)?), MAX_JSON_BYTES) {
            Ok(body) => {
                let value = parse(&body)?;
                self.cache.put(path, &body);
                self.offline.store(false, Ordering::Relaxed);
                Ok(value)
            }
            Err(error) if error.offline => {
                self.offline.store(true, Ordering::Relaxed);
                self.cache
                    .get(path)
                    .and_then(|body| parse(&body).ok())
                    .ok_or(error)
            }
            Err(error) => Err(error),
        }
    }

    fn delete(&self, path: &str) -> Result<(), RemoteError> {
        self.send(self.http.delete(self.url(path)?), MAX_JSON_BYTES)
            .map(drop)
    }

    fn send(&self, request: RequestBuilder, limit: usize) -> Result<Vec<u8>, RemoteError> {
        let response = request.send()?;
        let status = response.status();
        if status.is_success() {
            return read_body(response, limit);
        }
        let error: ApiError = read_body(response, MAX_ERROR_BYTES)
            .ok()
            .and_then(|body| serde_json::from_slice(&body).ok())
            .unwrap_or_default();
        if error.code == "UNAUTHORIZED"
            || (matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN)
                && error.message.is_empty())
        {
            return Err(
                "Reader API từ chối phiên này. Hãy đóng ứng dụng rồi mở lại bằng mục 8 trong Reader menu."
                    .into(),
            );
        }
        let message = if error.message.is_empty() || self.mentions_token(&error.message) {
            format!("Reader API báo lỗi (HTTP {}).", status.as_u16())
        } else {
            error.message
        };
        Err(RemoteError {
            message,
            offline: status.is_server_error(),
        })
    }

    /// Guards against a server that echoes request headers in its error text.
    fn mentions_token(&self, message: &str) -> bool {
        self.token
            .as_ref()
            .and_then(|token| token.to_str().ok())
            .is_some_and(|token| message.contains(token))
    }
}

const BOUNDARY: &str = "reader-desktop-7f3a9c51e2b84d06";

/// Reports when the last byte of an upload has been handed over.
struct Sending<R, F> {
    content: R,
    left: u64,
    sent: Option<F>,
}

impl<R: Read, F: FnOnce()> Read for Sending<R, F> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.content.read(buffer)?;
        self.left = self.left.saturating_sub(count as u64);
        if self.left == 0 {
            if let Some(sent) = self.sent.take() {
                sent();
            }
        }
        Ok(count)
    }
}

/// Accepts only `http://<loopback>[:port]/api`; `localhost` becomes `127.0.0.1` so that
/// name resolution can never send the token elsewhere.
pub fn normalize_endpoint(input: &str) -> Result<Url, String> {
    let invalid = || format!("Địa chỉ API phải nằm trên máy này và có dạng {DEFAULT_ENDPOINT}.");
    let input = input.trim();
    // Checked before parsing because the URL parser silently rewrites several of these.
    if input.contains(['@', '\\', '?', '#', '%'])
        || input.contains(char::is_whitespace)
        || input.contains("/.")
        || !input.to_ascii_lowercase().starts_with("http://")
    {
        return Err(invalid());
    }
    let mut url = Url::parse(input).map_err(|_| invalid())?;
    if url.host_str() == Some("localhost") {
        url.set_host(Some("127.0.0.1")).map_err(|_| invalid())?;
    }
    let loopback = url
        .host_str()
        .and_then(|host| host.trim_matches(['[', ']']).parse::<IpAddr>().ok())
        .is_some_and(|address| address.is_loopback());
    if !loopback
        || url.scheme() != "http"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/api"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(invalid());
    }
    Ok(url)
}

fn json_body(request: RequestBuilder, body: &serde_json::Value) -> RequestBuilder {
    request
        .header(header::CONTENT_TYPE, "application/json")
        .body(body.to_string())
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> Result<T, RemoteError> {
    serde_json::from_slice(body).map_err(|_| "Reader API trả về dữ liệu không hợp lệ.".into())
}

fn checked_id(id: &str) -> Result<&str, RemoteError> {
    if !id.is_empty()
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
    {
        Ok(id)
    } else {
        Err("Reader API trả về mã sách hoặc chương không hợp lệ.".into())
    }
}

fn read_body(mut response: Response, limit: usize) -> Result<Vec<u8>, RemoteError> {
    let deadline = Instant::now() + BODY_TIMEOUT;
    let mut body = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        let count = response
            .read(&mut chunk)
            .map_err(|_| "Mất kết nối khi tải dữ liệu.")?;
        if count == 0 {
            return Ok(body);
        }
        if body.len() + count > limit {
            return Err("Reader API trả về dữ liệu quá lớn.".into());
        }
        if Instant::now() > deadline {
            return Err("Reader API phản hồi quá lâu. Hãy thử lại.".into());
        }
        body.extend_from_slice(&chunk[..count]);
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::store::tests::Folder;
    use crate::store::Store;
    use std::{io::Write, net::TcpListener, thread};

    const TOKEN: &str = "launch-secret-123";

    pub fn reply(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// Serves one canned reply per connection and returns the lowercased requests.
    pub fn serve(replies: Vec<String>) -> (String, thread::JoinHandle<Vec<String>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/api", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            replies
                .into_iter()
                .map(|reply| {
                    let (mut stream, _) = listener.accept().unwrap();
                    let mut head = Vec::new();
                    let mut byte = [0u8; 1];
                    while !head.ends_with(b"\r\n\r\n") {
                        stream.read_exact(&mut byte).unwrap();
                        head.push(byte[0]);
                    }
                    let mut request = String::from_utf8(head).unwrap().to_lowercase();
                    let length = request
                        .split_once("content-length: ")
                        .map_or(0, |(_, rest)| rest.lines().next().unwrap().parse().unwrap());
                    let mut body = vec![0; length];
                    stream.read_exact(&mut body).unwrap();
                    request += &String::from_utf8_lossy(&body);
                    stream.write_all(reply.as_bytes()).unwrap();
                    request
                })
                .collect()
        });
        (endpoint, server)
    }

    pub fn launch(endpoint: &str) -> Launch {
        Launch::new(Some(endpoint.to_owned()), Some(TOKEN.to_owned())).unwrap()
    }

    pub fn client(endpoint: &str, launch: &Launch) -> Client {
        // Each test server has its own port, so tests never share a cache folder.
        let port = normalize_endpoint(endpoint)
            .unwrap()
            .port()
            .unwrap()
            .to_string();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/test-cache");
        let cache = Store::open(&root, &port).cache();
        cache.clear();
        Client::new(normalize_endpoint(endpoint).unwrap(), launch, ADMIN, cache).unwrap()
    }

    #[test]
    fn finds_the_running_api_from_the_launcher_files() {
        let folder = Folder::new("launcher");
        std::fs::create_dir_all(&folder.0).unwrap();
        let write = |name: &str, text: String| std::fs::write(folder.0.join(name), text).unwrap();
        write(
            "credentials.json",
            format!("\u{feff}{{\"apiToken\":\"{TOKEN}\"}}"),
        );
        // The first API answers but refuses the token; the second one is ours.
        let (other, refused) = serve(vec![reply("401 Unauthorized", "", r#"{"code":"X"}"#)]);
        let (endpoint, server) = serve(vec![reply("200 OK", "", r#"{"status":"UP"}"#)]);
        let port = |endpoint: &str| Url::parse(endpoint).unwrap().port().unwrap();
        write("state.json", format!("{{\"port\":{}}}", port(&other)));
        write(
            "web-state.json",
            format!("{{\"apiPort\":{}}}", port(&endpoint)),
        );
        let launch = Launch::running(&folder.0).unwrap();
        assert_eq!(launch.endpoint().unwrap().port(), Some(port(&endpoint)));
        refused.join().unwrap();
        assert!(server.join().unwrap()[0].contains(&format!("x-reader-token: {TOKEN}\r\n")));
    }

    #[test]
    fn normalizes_loopback_endpoints() {
        for input in [
            DEFAULT_ENDPOINT,
            " http://localhost:8081/api ",
            "HTTP://LOCALHOST:8081/api",
        ] {
            assert_eq!(
                normalize_endpoint(input).unwrap().as_str(),
                DEFAULT_ENDPOINT
            );
        }
        assert!(normalize_endpoint("http://[::1]:9000/api").is_ok());
    }

    #[test]
    fn rejects_unsafe_endpoints() {
        for input in [
            "",
            "127.0.0.1:8081/api",
            "https://127.0.0.1:8081/api",
            "http://reader.example.com/api",
            "http://192.168.1.2:8081/api",
            "http://0.0.0.0:8081/api",
            "http://localhost.example.com/api",
            "http://127.0.0.1.example.com/api",
            "http://user:pass@127.0.0.1:8081/api",
            "http://127.0.0.1:8081@example.com/api",
            "http://127.0.0.1:8081",
            "http://127.0.0.1:8081/api/",
            "http://127.0.0.1:8081/api/books",
            "http://127.0.0.1:8081/x/../api",
            "http://127.0.0.1:8081/%61pi",
            "http://127.0.0.1:8081/api?x=1",
            "http://127.0.0.1:8081/api?",
            "http://127.0.0.1:8081/api#x",
        ] {
            assert!(normalize_endpoint(input).is_err(), "{input}");
        }
    }

    #[test]
    fn token_is_bound_to_the_launch_endpoint() {
        let launch = launch("http://localhost:8081/api");
        let token = |input: &str| launch.token_for(&normalize_endpoint(input).unwrap());
        assert!(token(DEFAULT_ENDPOINT).is_some_and(|token| token.is_sensitive()));
        assert!(token("http://127.0.0.1:8082/api").is_none());
        assert!(token("http://127.0.0.2:8081/api").is_none());
        assert!(token("http://[::1]:8081/api").is_none());

        let unbound = Launch::new(None, Some(TOKEN.to_owned())).unwrap();
        assert!(unbound
            .token_for(&normalize_endpoint(DEFAULT_ENDPOINT).unwrap())
            .is_none());
    }

    #[test]
    fn invalid_token_error_does_not_echo_it() {
        let error = Launch::new(None, Some(format!("{TOKEN}\n"))).err().unwrap();
        assert!(!error.contains(TOKEN));
    }

    #[test]
    fn reads_books_and_empty_chapters_with_the_token() {
        let (endpoint, server) = serve(vec![
            reply("200 OK", "", r#"[{"id":"b1","title":"Sách  thử"}]"#),
            reply(
                "200 OK",
                "",
                r#"{"id":"b1","title":"Sách","chapters":[{"id":"c1","chapterNumber":1,"title":"Một"}]}"#,
            ),
            reply("200 OK", "", r#"{"title":"Một","plainText":""}"#),
        ]);
        let client = client(&endpoint, &launch(&endpoint));
        assert_eq!(client.books().unwrap()[0].title, "Sách thử");
        assert_eq!(client.book("b1").unwrap().chapters.unwrap().len(), 1);
        let chapter = client.chapter("b1", "c1").unwrap();
        assert_eq!(chapter.title, "Một");
        assert!(chapter.blocks.is_empty());

        let requests = server.join().unwrap();
        for (request, path) in
            requests
                .iter()
                .zip(["/api/books", "/api/books/b1", "/api/books/b1/chapters/c1"])
        {
            assert!(request.starts_with(&format!("get {path} http/1.1\r\n")));
            assert!(request.contains(&format!("x-reader-token: {TOKEN}\r\n")));
            assert!(!request.contains("cookie:"));
        }
    }

    #[test]
    fn other_endpoints_never_receive_the_token() {
        let (endpoint, server) = serve(vec![reply("200 OK", "", "null")]);
        let client = client(&endpoint, &launch("http://127.0.0.1:1/api"));
        assert!(client.books().unwrap().is_empty());
        assert!(!server.join().unwrap()[0].contains("x-reader-token"));
    }

    #[test]
    fn redirects_are_not_followed() {
        let target = TcpListener::bind("127.0.0.1:0").unwrap();
        target.set_nonblocking(true).unwrap();
        let location = format!(
            "Location: http://{}/api/books\r\n",
            target.local_addr().unwrap()
        );
        let (endpoint, server) = serve(vec![reply("302 Found", &location, "")]);
        assert!(client(&endpoint, &launch(&endpoint)).books().is_err());
        server.join().unwrap();
        assert!(target.accept().is_err());
    }

    #[test]
    fn server_errors_do_not_echo_the_token() {
        let (endpoint, server) = serve(vec![
            reply(
                "500 Internal Server Error",
                "",
                &format!(r#"{{"message":"bad header {TOKEN}"}}"#),
            ),
            reply("404 Not Found", "", r#"{"message":"Không tìm thấy sách."}"#),
        ]);
        let client = client(&endpoint, &launch(&endpoint));
        assert!(!client.books().err().unwrap().message.contains(TOKEN));
        assert_eq!(
            client.book("b1").err().unwrap().message,
            "Không tìm thấy sách."
        );
        server.join().unwrap();
    }

    #[test]
    fn saved_replies_are_used_only_while_the_api_is_unavailable() {
        let (endpoint, server) = serve(vec![
            reply("200 OK", "", r#"{"title":"Một","plainText":"Đã lưu"}"#),
            reply("502 Bad Gateway", "", ""),
            reply("404 Not Found", "", r#"{"message":"Đã xóa."}"#),
        ]);
        let client = client(&endpoint, &launch(&endpoint));
        client.chapter("b1", "c1").unwrap();
        assert!(!client.is_offline());
        let saved = client.chapter("b1", "c1").unwrap();
        assert_eq!(saved.blocks[0].text, "Đã lưu");
        assert!(client.is_offline());
        assert_eq!(client.chapter("b1", "c1").err().unwrap().message, "Đã xóa.");
        server.join().unwrap();
        assert!(client.chapter("b1", "c1").is_ok());
        assert!(client.chapter("b1", "c2").err().unwrap().offline);
    }

    #[test]
    fn uploads_the_whole_file_and_reports_when_it_is_sent() {
        let folder = crate::store::tests::Folder::new("upload");
        std::fs::create_dir_all(&folder.0).unwrap();
        let path = folder.0.join("Sách \"lạ\".EPUB".replace('"', "'"));
        std::fs::write(&path, "nội dung sách").unwrap();
        let (endpoint, server) = serve(vec![reply("201 Created", "", "{}")]);
        let client = client(&endpoint, &launch(&endpoint));
        let sent = Arc::new(AtomicBool::new(false));
        let flag = sent.clone();
        client
            .upload(&path, move || flag.store(true, Ordering::Relaxed))
            .unwrap();
        assert!(sent.load(Ordering::Relaxed));
        let request = server.join().unwrap().remove(0);
        assert!(request.contains("filename=\"book.epub\"\r\n\r\nnội dung sách\r\n--"));
        assert!(client.upload(Path::new("a.txt"), || ()).is_err());
    }

    #[test]
    fn accounts_are_sent_only_when_they_are_not_the_admin() {
        let (endpoint, server) = serve(vec![
            reply("200 OK", "", "null"),
            reply(
                "401 Unauthorized",
                "",
                r#"{"code":"INVALID_CREDENTIALS","message":"Sai mật khẩu."}"#,
            ),
        ]);
        let launch = launch(&endpoint);
        let admin = client(&endpoint, &launch);
        let member = Client::new(
            normalize_endpoint(&endpoint).unwrap(),
            &launch,
            "an_na",
            admin.cache.clone(),
        );
        member.unwrap().books().unwrap();
        assert_eq!(
            admin.sign_in("an_na", "x").err().unwrap().message,
            "Sai mật khẩu."
        );
        let requests = server.join().unwrap();
        assert!(requests[0].contains("x-reader-account: an_na\r\n"));
        assert!(!requests[1].contains("x-reader-account"));
    }

    #[test]
    fn validates_ids() {
        assert!(checked_id("3f2a-11").is_ok());
        assert!(checked_id("../books").is_err());
        assert!(checked_id("").is_err());
    }
}
