//! The little HTTP that the links of agents speak with the host.

use std::io;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};

const MOST_HEAD: usize = 16 * 1024;
const MOST_BODY: usize = 8 * 1024 * 1024;
const MOST_HEADERS: usize = 32;

pub(super) struct Request {
    pub(super) path: String,
    pub(super) body: Vec<u8>,
}

/// How long the head and the body of a message are, and what its first line says.
type Start<T> = (usize, usize, T);

fn invalid(reason: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

/// Reads the next message. `None` when the other side is done.
async fn message<T>(
    stream: &mut (impl AsyncRead + Unpin),
    kept: &mut Vec<u8>,
    start: impl Fn(&[u8]) -> io::Result<Option<Start<T>>>,
) -> io::Result<Option<(T, Vec<u8>)>> {
    let (head, length, start) = loop {
        if let Some(start) = start(kept)? {
            break start;
        }
        if kept.len() > MOST_HEAD {
            return Err(invalid("the head of the message is too large"));
        }
        if stream.read_buf(kept).await? == 0 {
            return if kept.is_empty() {
                Ok(None)
            } else {
                Err(io::ErrorKind::UnexpectedEof.into())
            };
        }
    };
    if length > MOST_BODY {
        return Err(invalid("the body is too large"));
    }
    while kept.len() < head + length {
        if stream.read_buf(kept).await? == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
    }
    let body = kept[head..head + length].to_vec();
    kept.drain(..head + length);
    Ok(Some((start, body)))
}

fn head(parsed: httparse::Result<usize>) -> io::Result<Option<usize>> {
    match parsed {
        Ok(httparse::Status::Complete(head)) => Ok(Some(head)),
        Ok(httparse::Status::Partial) => Ok(None),
        Err(_) => Err(invalid("the message is not HTTP")),
    }
}

fn length(headers: &[httparse::Header<'_>]) -> io::Result<usize> {
    let mut length = 0;
    for header in headers {
        if header.name.eq_ignore_ascii_case("content-length") {
            length = std::str::from_utf8(header.value)
                .ok()
                .and_then(|value| value.trim().parse::<usize>().ok())
                .ok_or_else(|| invalid("the length of the body is not a number"))?;
        } else if header.name.eq_ignore_ascii_case("transfer-encoding") {
            return Err(invalid("the body has no known length"));
        }
    }
    Ok(length)
}

pub(super) async fn read(
    stream: &mut (impl AsyncRead + Unpin),
    kept: &mut Vec<u8>,
) -> io::Result<Option<Request>> {
    let request = message(stream, kept, |kept| {
        let mut headers = [httparse::EMPTY_HEADER; MOST_HEADERS];
        let mut request = httparse::Request::new(&mut headers);
        let Some(head) = head(request.parse(kept))? else {
            return Ok(None);
        };
        let path = request.path.unwrap_or_default().to_owned();
        Ok(Some((head, length(request.headers)?, path)))
    });
    Ok(request.await?.map(|(path, body)| Request { path, body }))
}

pub(super) async fn answer(
    stream: &mut (impl AsyncWrite + Unpin),
    status: u16,
    body: &[u8],
) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        204 => "No Content",
        404 => "Not Found",
        409 => "Conflict",
        410 => "Gone",
        413 => "Content Too Large",
        _ => "Bad Request",
    };
    write(stream, &format!("HTTP/1.1 {status} {reason}"), body).await
}

/// Asks the host as a link does.
pub(super) async fn ask(
    stream: &mut (impl AsyncRead + AsyncWrite + Unpin),
    path: &str,
    body: &Value,
) -> io::Result<(u16, Value)> {
    let start = format!("POST {path} HTTP/1.1\r\nhost: kodosi");
    write(stream, &start, body.to_string().as_bytes()).await?;
    let mut kept = Vec::new();
    let answer = message(stream, &mut kept, |kept| {
        let mut headers = [httparse::EMPTY_HEADER; MOST_HEADERS];
        let mut response = httparse::Response::new(&mut headers);
        let Some(head) = head(response.parse(kept))? else {
            return Ok(None);
        };
        let status = response.code.unwrap_or_default();
        Ok(Some((head, length(response.headers)?, status)))
    });
    let (status, body) = answer.await?.ok_or(io::ErrorKind::UnexpectedEof)?;
    let body = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&body)?
    };
    Ok((status, body))
}

async fn write(stream: &mut (impl AsyncWrite + Unpin), start: &str, body: &[u8]) -> io::Result<()> {
    let head = format!(
        "{start}\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}
