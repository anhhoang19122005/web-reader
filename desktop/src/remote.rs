//! Blocking client for the Reader API on this machine. Call it from background threads only.
//! The launch token lives in memory and is only sent to the endpoint it was issued for.

use std::{
    io::Read,
    net::IpAddr,
    time::{Duration, Instant},
};

use reqwest::{
    blocking::{Client as Http, Response},
    header::{self, HeaderMap, HeaderValue},
    redirect, StatusCode, Url,
};
use serde::{de::DeserializeOwned, Deserialize};

use crate::epub::{normalize_inline, Chapter};

pub const DEFAULT_ENDPOINT: &str = "http://127.0.0.1:8081/api";
const TOKEN_HEADER: &str = "x-reader-token";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const BODY_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_JSON_BYTES: usize = 32 << 20;
const MAX_ERROR_BYTES: usize = 64 << 10;

#[derive(Debug)]
pub struct RemoteError {
    pub message: String,
}

impl From<String> for RemoteError {
    fn from(message: String) -> Self {
        Self { message }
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
        if error.is_timeout() {
            "Reader API phản hồi quá lâu. Hãy thử lại.".into()
        } else {
            "Không kết nối được Reader API trên máy này. Hãy chạy Reader menu và chọn mục 8.".into()
        }
    }
}

#[derive(Deserialize)]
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
    pub continue_chapter_id: Option<String>,
}

#[derive(Deserialize)]
pub struct BookDetail {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub author: String,
    pub chapters: Option<Vec<ChapterSummary>>,
}

#[derive(Deserialize)]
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

#[derive(Default, Deserialize)]
#[serde(default)]
struct ApiError {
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
}

impl Client {
    /// `endpoint` must come from [`normalize_endpoint`].
    pub fn new(endpoint: Url, launch: &Launch) -> Result<Self, RemoteError> {
        let token = launch.token_for(&endpoint);
        let mut headers = HeaderMap::new();
        headers.insert(header::ACCEPT, HeaderValue::from_static("application/json"));
        if let Some(token) = &token {
            headers.insert(TOKEN_HEADER, token.clone());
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
        })
    }

    pub fn endpoint(&self) -> &Url {
        &self.endpoint
    }

    pub fn books(&self) -> Result<Vec<BookSummary>, RemoteError> {
        let mut books = self
            .get::<Option<Vec<BookSummary>>>("/books")?
            .unwrap_or_default();
        for book in &mut books {
            book.title = normalize_inline(&book.title);
            book.author = normalize_inline(&book.author);
        }
        Ok(books)
    }

    pub fn book(&self, id: &str) -> Result<BookDetail, RemoteError> {
        self.get(&format!("/books/{}", checked_id(id)?))
    }

    pub fn chapter(&self, book: &str, chapter: &str) -> Result<Chapter, RemoteError> {
        let body: ChapterBody = self.get(&format!(
            "/books/{}/chapters/{}",
            checked_id(book)?,
            checked_id(chapter)?
        ))?;
        Ok(Chapter::from_plain_text(
            &body.title,
            &body.plain_text.unwrap_or_default(),
        ))
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, RemoteError> {
        let url = Url::parse(&format!("{}{path}", self.endpoint))
            .map_err(|_| "Địa chỉ API không hợp lệ.")?;
        let response = self.http.get(url).send()?;
        let status = response.status();
        if status.is_success() {
            let body = read_body(response, MAX_JSON_BYTES)?;
            return serde_json::from_slice(&body)
                .map_err(|_| "Reader API trả về dữ liệu không hợp lệ.".into());
        }
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(
                "Reader API từ chối phiên này. Hãy đóng ứng dụng rồi mở lại bằng mục 8 trong Reader menu."
                    .into(),
            );
        }
        let error: ApiError = read_body(response, MAX_ERROR_BYTES)
            .ok()
            .and_then(|body| serde_json::from_slice(&body).ok())
            .unwrap_or_default();
        if error.message.is_empty() || self.mentions_token(&error.message) {
            Err(format!("Reader API báo lỗi (HTTP {}).", status.as_u16()).into())
        } else {
            Err(error.message.into())
        }
    }

    /// Guards against a server that echoes request headers in its error text.
    fn mentions_token(&self, message: &str) -> bool {
        self.token
            .as_ref()
            .and_then(|token| token.to_str().ok())
            .is_some_and(|token| message.contains(token))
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
        .and_then(|host| {
            host.trim_matches(['[', ']'])
                .parse::<IpAddr>()
                .ok()
        })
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
mod tests {
    use super::*;
    use std::{io::Write, net::TcpListener, thread};

    const TOKEN: &str = "launch-secret-123";

    fn reply(status: &str, headers: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    /// Serves one canned reply per connection and returns the lowercased request heads.
    fn serve(replies: Vec<String>) -> (String, thread::JoinHandle<Vec<String>>) {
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
                    stream.write_all(reply.as_bytes()).unwrap();
                    String::from_utf8(head).unwrap().to_lowercase()
                })
                .collect()
        });
        (endpoint, server)
    }

    fn launch(endpoint: &str) -> Launch {
        Launch::new(Some(endpoint.to_owned()), Some(TOKEN.to_owned())).unwrap()
    }

    fn client(endpoint: &str, launch: &Launch) -> Client {
        Client::new(normalize_endpoint(endpoint).unwrap(), launch).unwrap()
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
        assert_eq!(chapter.pages.len(), 1);
        assert!(chapter.pages[0].is_empty());

        let requests = server.join().unwrap();
        for (request, path) in requests.iter().zip([
            "/api/books",
            "/api/books/b1",
            "/api/books/b1/chapters/c1",
        ]) {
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
    fn validates_ids() {
        assert!(checked_id("3f2a-11").is_ok());
        assert!(checked_id("../books").is_err());
        assert!(checked_id("").is_err());
    }
}
