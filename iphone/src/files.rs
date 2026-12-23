//! Liefert Dateiinhalte an die Oberfläche auf dem Mac und an gekoppelte iPhones. Adressiert wird nur über Datenbank-Kennungen, nie über Pfade.
use doczilla_core::{kind, Engine};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use http::{header, Request, Response, StatusCode};

const CHUNK: u64 = 4_000_000;

pub fn serve(core: Option<&Engine>, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let range = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok());
    core.and_then(|core| answer(core, request.uri().path(), range)).unwrap_or_else(|| {
        Response::builder().status(StatusCode::NOT_FOUND).header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*").body(Vec::new()).unwrap()
    })
}

fn answer(core: &Engine, path: &str, range: Option<&str>) -> Option<Response<Vec<u8>>> {
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    match parts.as_slice() {
        ["file", id] => {
            let path = core.path_of(id.parse().ok()?).ok()?;
            let mime = kind::mime_of(&kind::ext_of(path.file_name()?.to_str()?));
            let mut file = File::open(path).ok()?;
            let total = file.metadata().ok()?.len();
            let Some((start, end)) = range.and_then(|r| parse(r, total)) else {
                let mut data = Vec::with_capacity(total as usize);
                file.read_to_end(&mut data).ok()?;
                return reply(StatusCode::OK, mime, data, None);
            };
            let end = end.min(start + CHUNK - 1);
            file.seek(SeekFrom::Start(start)).ok()?;
            let mut data = Vec::new();
            file.take(end - start + 1).read_to_end(&mut data).ok()?;
            reply(StatusCode::PARTIAL_CONTENT, mime, data, Some(format!("bytes {start}-{end}/{total}")))
        }
        ["attachment", id, index] => {
            let (name, data) = core.attachment(id.parse().ok()?, index.parse().ok()?).ok()?;
            reply(StatusCode::OK, kind::mime_of(&kind::ext_of(&name)), data, None)
        }
        ["thumb", id, size] => {
            let size: u32 = size.parse().ok()?;
            reply(StatusCode::OK, "image/png", std::fs::read(core.thumbnail(id.parse().ok()?, size.clamp(64, 2000))?).ok()?, None)
        }
        _ => None,
    }
}

fn reply(status: StatusCode, mime: &str, data: Vec<u8>, range: Option<String>) -> Option<Response<Vec<u8>>> {
    let mut builder = Response::builder().status(status).header(header::CONTENT_TYPE, mime).header(header::ACCEPT_RANGES, "bytes")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*").header("X-Content-Type-Options", "nosniff");
    if let Some(range) = range { builder = builder.header(header::CONTENT_RANGE, range); }
    builder.body(data).ok()
}

/// Versteht "bytes=0-99", "bytes=100-" und "bytes=-100".
fn parse(range: &str, total: u64) -> Option<(u64, u64)> {
    let (start, end) = range.strip_prefix("bytes=")?.split(',').next()?.split_once('-')?;
    let (start, end) = match (start.parse::<u64>().ok(), end.parse::<u64>().ok()) {
        (Some(start), end) => (start, end.unwrap_or(u64::MAX)),
        (None, Some(last)) => (total.saturating_sub(last), u64::MAX),
        _ => return None,
    };
    (start < total && start <= end).then(|| (start, end.min(total - 1)))
}

#[cfg(test)]
mod tests {
    #[test]
    fn bereiche() {
        assert_eq!(super::parse("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(super::parse("bytes=900-", 1000), Some((900, 999)));
        assert_eq!(super::parse("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(super::parse("bytes=1000-", 1000), None);
    }
}
