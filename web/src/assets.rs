//! The interface's own files. Their address carries a stamp of what they hold,
//! so a browser can keep them until the next version. The page that names the
//! stamp is always fetched again.
use anyhow::{ensure, Context, Result};
use axum::{
    body::Bytes,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use flate2::{write::GzEncoder, Compression};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fs, io::Write, path::Path};

/// Stands for the stamp in index.html.
const STAMP: &str = "{assets}";

struct File {
    mime: &'static str,
    plain: Bytes,
    gzip: Option<Bytes>,
}

pub struct Assets {
    pub stamp: String,
    files: HashMap<&'static str, File>,
}

impl File {
    fn new(mime: &'static str, plain: Vec<u8>) -> Self {
        let small = gzip(&plain, Compression::default());
        // Fonts are compressed already.
        let gzip = (small.len() < plain.len() / 10 * 9).then(|| small.into());
        let plain = plain.into();
        Self { mime, plain, gzip }
    }
}

impl Assets {
    pub fn load(root: &Path, page: &str) -> Result<Self> {
        let mut files = HashMap::new();
        // Never serve arbitrary paths, build metadata or neighboring private files.
        for (name, mime) in [
            ("/app.css", "text/css"),
            ("/base.css", "text/css"),
            ("/app.js", "text/javascript"),
            ("/charts.js", "text/javascript"),
            ("/sync.js", "text/javascript"),
            ("/brand.svg", "image/svg+xml"),
            ("/fonts/OFL-JetBrainsMono.txt", "text/plain"),
            ("/fonts/OFL-VT323.txt", "text/plain"),
            ("/media/OFL-Inter.txt", "text/plain"),
            ("/RENDERER-LICENSES.txt", "text/plain"),
            ("/media/Inter-Regular.ttf", "font/ttf"),
            ("/media/Inter-SemiBold.ttf", "font/ttf"),
            ("/fonts/jetbrains-mono-400.woff2", "font/woff2"),
            ("/fonts/jetbrains-mono-500.woff2", "font/woff2"),
            ("/fonts/jetbrains-mono-700.woff2", "font/woff2"),
            ("/fonts/vt323.woff2", "font/woff2"),
        ] {
            let path = root.join(&name[1..]);
            let mut bytes =
                fs::read(path).with_context(|| format!("Missing renderer asset {name}"))?;
            ensure!(
                !bytes.is_empty(),
                "Empty asset {name}. Build the renderer with desktop/sync.js."
            );
            if mime == "text/css" {
                // Keep fonts beside the stylesheet that asks for them.
                let css = String::from_utf8(bytes).context("Invalid stylesheet")?;
                bytes = css.replace("url(\"/fonts/", "url(\"./fonts/").into();
            }
            files.insert(name, File::new(mime, bytes));
        }
        for (name, mime, text) in [
            (
                "/web.js",
                "text/javascript",
                include_str!("../public/web.js"),
            ),
            ("/web.css", "text/css", include_str!("../public/web.css")),
            ("/LICENSE", "text/plain", include_str!("../../LICENSE")),
        ] {
            files.insert(name, File::new(mime, text.into()));
        }
        let mut names: Vec<_> = files.keys().collect();
        names.sort();
        let mut hash = Sha256::new_with_prefix(env!("CARGO_PKG_VERSION"));
        for name in names {
            hash.update(Sha256::digest(name));
            hash.update(Sha256::digest(&files[name].plain));
        }
        let stamp = format!("{:x}", hash.finalize())[..16].to_owned();
        let page = page.replace(STAMP, &stamp).into();
        files.insert("/", File::new("text/html; charset=utf-8", page));
        Ok(Self { stamp, files })
    }

    pub fn get(&self, path: &str, headers: &HeaderMap) -> Response {
        // An open page may ask for the stamp of a version that is gone. It
        // gets today's file, but keeps nothing under the old address.
        let (stamp, name) = match path.get(1..).and_then(|rest| rest.split_once('/')) {
            Some((stamp, name)) if stamp.len() == 16 && !name.is_empty() => {
                (stamp, &path[stamp.len() + 1..])
            }
            _ => ("", path),
        };
        let name = if name == "/index.html" && stamp.is_empty() {
            "/"
        } else {
            name
        };
        let Some(file) = self.files.get(name) else {
            return StatusCode::NOT_FOUND.into_response();
        };
        let mut out = match &file.gzip {
            Some(gzip) if accepts_gzip(headers) => {
                ([(header::CONTENT_ENCODING, "gzip")], gzip.clone()).into_response()
            }
            _ => file.plain.clone().into_response(),
        };
        let kept = if stamp == self.stamp {
            "public, max-age=31536000, immutable"
        } else {
            "no-store"
        };
        for (field, value) in [
            (header::CONTENT_TYPE, file.mime),
            (header::CACHE_CONTROL, kept),
            (header::VARY, "accept-encoding"),
        ] {
            out.headers_mut().insert(field, value.parse().unwrap());
        }
        out
    }
}

pub fn gzip(bytes: &[u8], level: Compression) -> Vec<u8> {
    let mut out = GzEncoder::new(Vec::new(), level);
    out.write_all(bytes)
        .and_then(|()| out.finish())
        .expect("writing to memory")
}

pub fn accepts_gzip(headers: &HeaderMap) -> bool {
    headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.split(',').any(|one| {
                let mut parts = one.split(';').map(str::trim);
                parts.next() == Some("gzip")
                    && !parts
                        .any(|q| q.strip_prefix("q=").and_then(|n| n.parse().ok()) == Some(0.0))
            })
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::read::GzDecoder;
    use std::io::Read;

    fn renderer(root: &Path) {
        for folder in ["fonts", "media"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        for name in [
            "app.css",
            "base.css",
            "app.js",
            "charts.js",
            "sync.js",
            "brand.svg",
            "RENDERER-LICENSES.txt",
            "fonts/OFL-JetBrainsMono.txt",
            "fonts/OFL-VT323.txt",
            "fonts/jetbrains-mono-400.woff2",
            "fonts/jetbrains-mono-500.woff2",
            "fonts/jetbrains-mono-700.woff2",
            "fonts/vt323.woff2",
            "media/OFL-Inter.txt",
            "media/Inter-Regular.ttf",
            "media/Inter-SemiBold.ttf",
        ] {
            fs::write(root.join(name), name).unwrap();
        }
        fs::write(root.join("app.js"), "diary();\n".repeat(400)).unwrap();
        let css = "@font-face{src:url(\"/fonts/vt323.woff2\")}";
        fs::write(root.join("base.css"), css).unwrap();
    }

    const PAGE: &str = include_str!("../public/index.html");

    async fn body(response: Response) -> Vec<u8> {
        axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap()
            .to_vec()
    }

    fn header(response: &Response, name: header::HeaderName) -> &str {
        let value = response.headers().get(name);
        value.map_or("", |value| value.to_str().unwrap())
    }

    #[test]
    fn the_charts_are_as_needed_as_the_rest() {
        let temp = tempfile::tempdir().unwrap();
        renderer(temp.path());
        assert!(Assets::load(temp.path(), PAGE).is_ok());
        fs::remove_file(temp.path().join("charts.js")).unwrap();
        let error = Assets::load(temp.path(), PAGE).err().unwrap();
        assert_eq!(error.to_string(), "Missing renderer asset /charts.js");
    }

    #[tokio::test]
    async fn only_stamped_files_are_kept_and_the_page_never_is() -> Result<()> {
        let temp = tempfile::tempdir()?;
        renderer(temp.path());
        let assets = Assets::load(temp.path(), PAGE)?;
        let plain = HeaderMap::new();
        let page = body(assets.get("/", &plain)).await;
        let page = String::from_utf8(page)?;
        assert!(!page.contains(STAMP));

        let mut named = 0;
        for address in page.split('"').filter(|part| part.contains(&assets.stamp)) {
            let file = assets.get(address, &plain);
            assert_eq!(file.status(), StatusCode::OK, "{address}");
            assert!(header(&file, header::CACHE_CONTROL).contains("immutable"));
            named += 1;
        }
        assert!(named >= 6, "the page names its files by stamp");

        let old = "/0123456789abcdef/app.js";
        for address in ["/", "/index.html", "/app.js", "/LICENSE", old] {
            let file = assets.get(address, &plain);
            assert_eq!(file.status(), StatusCode::OK, "{address}");
            let kept = header(&file, header::CACHE_CONTROL);
            assert_eq!(kept, "no-store", "{address}");
        }
        let stamp = &assets.stamp;
        for address in [
            format!("/{stamp}/"),
            format!("/{stamp}/index.html"),
            format!("/{stamp}/../app.js"),
            format!("/{stamp}/{stamp}/app.js"),
            "/meta.json".into(),
            "".into(),
            "/é/app.js".into(),
        ] {
            let file = assets.get(&address, &plain);
            assert_eq!(file.status(), StatusCode::NOT_FOUND, "{address}");
        }

        let css = body(assets.get("/base.css", &plain)).await;
        assert_eq!(css, b"@font-face{src:url(\"./fonts/vt323.woff2\")}");
        fs::write(temp.path().join("sync.js"), "changed")?;
        assert_ne!(Assets::load(temp.path(), PAGE)?.stamp, *stamp);
        Ok(())
    }

    #[tokio::test]
    async fn files_are_compressed_for_browsers_that_ask() -> Result<()> {
        let temp = tempfile::tempdir()?;
        renderer(temp.path());
        let assets = Assets::load(temp.path(), PAGE)?;
        let whole = body(assets.get("/app.js", &HeaderMap::new())).await;
        for (accepts, expected) in [
            ("gzip, deflate, br", "gzip"),
            ("br, gzip;q=0.5", "gzip"),
            ("br", ""),
            ("gzip;q=0", ""),
            ("identity", ""),
        ] {
            let mut headers = HeaderMap::new();
            headers.insert(header::ACCEPT_ENCODING, accepts.parse()?);
            let file = assets.get("/app.js", &headers);
            let encoding = header(&file, header::CONTENT_ENCODING);
            assert_eq!(encoding, expected, "{accepts}");
            assert_eq!(header(&file, header::VARY), "accept-encoding");
            assert_eq!(header(&file, header::CONTENT_TYPE), "text/javascript");
            let sent = body(file).await;
            if expected.is_empty() {
                assert_eq!(sent, whole);
            } else {
                assert!(sent.len() < whole.len() / 4);
                let mut read = Vec::new();
                GzDecoder::new(&sent[..]).read_to_end(&mut read)?;
                assert_eq!(read, whole);
            }
            // Nothing is gained on a small or already compressed file.
            let font = assets.get("/fonts/vt323.woff2", &headers);
            assert_eq!(header(&font, header::CONTENT_ENCODING), "");
        }
        Ok(())
    }
}
