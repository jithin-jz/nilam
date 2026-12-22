//! Fetches something small over HTTP.
#![expect(unsafe_code, reason = "WinHTTP is only reachable through FFI")]

use std::ffi::c_void;

use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_OPEN_REQUEST_FLAGS,
    WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER,
    WINHTTP_QUERY_LOCATION, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
    WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse, WinHttpSendRequest,
    WinHttpSetOption, WinHttpSetTimeouts,
};
use windows::core::{Error, HSTRING, PCWSTR, w};

const TIMEOUT_MS: i32 = 8000;
/// A forecast is about 1 KB, the installer 30.
const MAX_BYTES: usize = 1024 * 1024;

pub struct Request<'a> {
    pub host: &'a str,
    pub port: u16,
    /// Over TLS, with the server's certificate checked.
    pub secure: bool,
    /// Path and query.
    pub path: &'a str,
    pub user_agent: &'a str,
}

/// What a server says before it sends anything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub status: u32,
    /// Where it says to look instead.
    pub location: Option<String>,
}

impl Request<'_> {
    /// The text at the address. Blocks until it is there, and goes through the
    /// proxy the user has set up.
    ///
    /// # Errors
    /// In words, for a person: no connection, a status other than success, or an
    /// answer that is far too long.
    pub fn text(&self) -> Result<String, String> {
        self.bytes()
            .map(|body| String::from_utf8_lossy(&body).into_owned())
    }

    /// Like `text`, for what is not text or has to stay exactly as it is.
    ///
    /// # Errors
    /// Like `text`.
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        let open = self.send(true)?;
        let status = status(&open.request)?;
        if !(200..300).contains(&status) {
            return Err(format!("{} answered {status}", self.host));
        }
        let mut body = Vec::new();
        let mut part = [0u8; 4096];
        loop {
            let mut read = 0;
            // SAFETY: the request is open, and the buffer as large as is said.
            unsafe { WinHttpReadData(open.request.0, part.as_mut_ptr().cast(), 4096, &raw mut read) }
                .map_err(words)?;
            if read == 0 {
                return Ok(body);
            }
            body.extend_from_slice(&part[..(read as usize).min(part.len())]);
            if body.len() > MAX_BYTES {
                return Err(format!("{} sent far more than was asked for", self.host));
            }
        }
    }

    /// What the server answers, whatever that is. When it says to look somewhere
    /// else, that is the answer, and nobody goes there.
    ///
    /// # Errors
    /// In words, when there was no answer at all.
    pub fn answer(&self) -> Result<Answer, String> {
        let open = self.send(false)?;
        Ok(Answer {
            status: status(&open.request)?,
            location: location(&open.request),
        })
    }

    fn send(&self, follow: bool) -> Result<Open, String> {
        // SAFETY: strings and numbers outlive the calls that read them, every
        // handle is closed when its owner is dropped, and none is used after.
        unsafe {
            let session = Handle::own(WinHttpOpen(
                &HSTRING::from(self.user_agent),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            ))?;
            WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS).map_err(words)?;
            let server = Handle::own(WinHttpConnect(session.0, &HSTRING::from(self.host), self.port, 0))?;
            let request = Handle::own(WinHttpOpenRequest(
                server.0,
                w!("GET"),
                &HSTRING::from(self.path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                if self.secure {
                    WINHTTP_FLAG_SECURE
                } else {
                    WINHTTP_OPEN_REQUEST_FLAGS(0)
                },
            ))?;
            if !follow {
                let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
                WinHttpSetOption(
                    Some(request.0.cast_const()),
                    WINHTTP_OPTION_REDIRECT_POLICY,
                    Some(&never),
                )
                .map_err(words)?;
            }
            WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(words)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(words)?;
            Ok(Open {
                request,
                _server: server,
                _session: session,
            })
        }
    }
}

/// A request whose answer has begun. Fields are dropped in order: the request
/// goes before what it belongs to.
struct Open {
    request: Handle,
    _server: Handle,
    _session: Handle,
}

/// `None` when the server names no other place.
fn location(request: &Handle) -> Option<String> {
    let mut text = [0u16; 2048];
    let mut size = u32::try_from(size_of_val(&text)).ok()?;
    // SAFETY: the buffer is a local, and its size in bytes goes along.
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            Some(text.as_mut_ptr().cast()),
            &raw mut size,
            std::ptr::null_mut(),
        )
    }
    .ok()?;
    Some(String::from_utf16_lossy(text.get(..size as usize / 2)?))
}

fn status(request: &Handle) -> Result<u32, String> {
    let (mut status, mut size) = (0u32, 4u32);
    // SAFETY: the number is a local, and its size goes along.
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &raw mut size,
            std::ptr::null_mut(),
        )
    }
    .map_err(words)?;
    Ok(status)
}

/// `WinHTTP`'s own errors are not in Windows' table of messages, so those come
/// out as a number.
#[expect(clippy::needless_pass_by_value, reason = "for map_err")]
fn words(error: Error) -> String {
    const NAME_NOT_RESOLVED: i32 = 12007;
    const TIMEOUT: i32 = 12002;
    const CANNOT_CONNECT: i32 = 12029;
    match error.code().0 & 0xffff {
        TIMEOUT => "the server took too long to answer".to_owned(),
        NAME_NOT_RESOLVED => "the server's address could not be found".to_owned(),
        CANNOT_CONNECT => "could not connect to the server".to_owned(),
        code => format!("the request failed: {code} {}", error.message())
            .trim_end()
            .to_owned(),
    }
}

struct Handle(*mut c_void);

impl Handle {
    fn own(handle: *mut c_void) -> Result<Self, String> {
        if handle.is_null() {
            Err(words(Error::from_thread()))
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of an open handle.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    /// Answers one request with `response`, and returns the request.
    fn serve<T>(response: &str, ask: fn(&Request<'static>) -> T) -> (T, String) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let response = response.to_owned();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let length = stream.read(&mut request).unwrap();
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8_lossy(&request[..length]).into_owned()
        });
        let request = Request {
            host: "127.0.0.1",
            port,
            secure: false,
            path: "/v1/x?a=1&b=-2.5",
            user_agent: "Test/1",
        };
        (ask(&request), server.join().unwrap())
    }

    #[test]
    fn asks_as_told_and_returns_the_text() {
        let (answer, request) = serve(
            "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n{\"t\":\"é\"}",
            Request::text,
        );
        assert_eq!(answer.as_deref(), Ok("{\"t\":\"é\"}"));
        assert!(
            request.starts_with("GET /v1/x?a=1&b=-2.5 HTTP/1.1\r\n"),
            "{request}"
        );
        assert!(request.contains("User-Agent: Test/1\r\n"), "{request}");
    }

    #[test]
    fn an_error_page_is_not_an_answer() {
        let (answer, _) = serve("HTTP/1.1 503 Busy\r\nContent-Length: 4\r\n\r\nbusy", |request| {
            request.text()
        });
        assert_eq!(answer, Err("127.0.0.1 answered 503".to_owned()));
    }

    #[test]
    fn being_sent_elsewhere_is_an_answer_too() {
        let moved = "HTTP/1.1 302 Found\r\nLocation: https://example.org/a%20b\r\nContent-Length: 0\r\n\r\n";
        let (answer, _) = serve(moved, Request::answer);
        let expected = Answer {
            status: 302,
            location: Some("https://example.org/a%20b".to_owned()),
        };
        assert_eq!(answer, Ok(expected));
        let (answer, _) = serve("HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n", |request| {
            request.answer()
        });
        assert_eq!(answer.map(|a| (a.status, a.location)), Ok((404, None)));
    }

    #[test]
    fn nobody_there_is_an_error_in_words() {
        // Bound and closed again, so nothing listens on it.
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let request = Request {
            host: "127.0.0.1",
            port,
            secure: false,
            path: "/",
            user_agent: "Test/1",
        };
        assert_eq!(request.text(), Err("could not connect to the server".to_owned()));
    }
}
