//! One approved HTTPS GET. No redirects, ambient credentials or persistent cookies.
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::IpAddr,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use url::{Host, Url};

const MAX_BYTES: usize = 2 * 1024 * 1024;
const MAX_TEXT: usize = 64 * 1024;
const SEARCH: &str = "https://html.duckduckgo.com/html/";

type Result<T> = std::result::Result<T, String>;

fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            !v.is_private()
                && !v.is_loopback()
                && !v.is_link_local()
                && !v.is_documentation()
                && !matches!(
                    v.octets(),
                    [0 | 224..=255, ..]
                        | [100, 64..=127, ..]
                        | [192, 0, 0, _]
                        | [192, 88, 99, _]
                        | [198, 18..=19, ..]
                )
        }
        // Only global unicast. Exclude transition mechanisms, special-use
        // and documentation space, including IETF assignments and 6to4.
        IpAddr::V6(v) => {
            matches!(v.segments(), [0x2000..=0x3ffd, ..])
                && !matches!(v.segments(), [0x2001, 0..=0x1ff | 0xdb8, ..] | [0x2002, ..])
        }
    }
}

fn target(name: &str, args: &Value) -> Result<Url> {
    let control =
        |c: char| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let url = match name {
        "web_search" => {
            let query = args["query"].as_str().ok_or("invalid_query")?;
            if query.trim().is_empty() || query.len() > 1024 || query.chars().any(control) {
                return Err("invalid_query".into());
            }
            let mut url = Url::parse(SEARCH).unwrap();
            url.query_pairs_mut().append_pair("q", query);
            url
        }
        "fetch_url" | "download_file" => {
            let raw = args["url"].as_str().ok_or("invalid_url")?;
            let authority = raw
                .strip_prefix("https://")
                .ok_or("https_required")?
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default();
            if raw.len() > 4096
                || raw.chars().any(|c| control(c) || c.is_whitespace())
                || raw.contains(['\\', '"'])
                || authority.is_empty()
                || authority.contains(['@', '%'])
            {
                return Err("invalid_url".into());
            }
            Url::parse(raw).map_err(|_| "invalid_url")?
        }
        _ => return Err("unknown_tool".into()),
    };
    if url.port_or_known_default() != Some(443)
        || url.fragment().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.as_str().len() > 4096
    {
        return Err("invalid_url".into());
    }
    let allowed = match url.host() {
        Some(Host::Domain(host)) => {
            host.len() <= 253
                && host.contains('.')
                && !matches!(
                    host.rsplit('.').next(),
                    Some(
                        "localhost"
                            | "local"
                            | "lan"
                            | "internal"
                            | "home"
                            | "arpa"
                            | "onion"
                            | "test"
                            | "invalid"
                    )
                )
                && host.split('.').all(|label| {
                    !label.is_empty()
                        && label.len() <= 63
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || c == b'-')
                })
        }
        Some(Host::Ipv4(ip)) => public(ip.into()),
        Some(Host::Ipv6(ip)) => public(ip.into()),
        None => false,
    };
    if !allowed {
        return Err("non_public_destination".into());
    }
    Ok(url)
}

pub(crate) fn validate(name: &str, args: &Value) -> Result<()> {
    target(name, args).map(drop)
}

fn check(cancel: &AtomicBool, deadline: Instant) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        return Err("cancelled".into());
    }
    if Instant::now() >= deadline {
        return Err("web_timeout".into());
    }
    Ok(())
}

// The resolver is a separate, cancellable process. Limit stdout independently
// of curl's header check, including responses without a Content-Length.
fn run(
    mut cmd: Command,
    input: &[u8],
    max: usize,
    deadline: Instant,
    cancel: &AtomicBool,
) -> Result<Vec<u8>> {
    check(cancel, deadline)?;
    let mut child = cmd
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "web_dependency_missing")?;
    let stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .take(max as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "web_read_failed")?;
        if bytes.len() > max {
            return Err("web_limit");
        }
        Ok(bytes)
    });
    let outcome: Result<_> = (|| {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input)
            .map_err(|_| "web_request_failed")?;
        loop {
            check(cancel, deadline)?;
            if let Some(status) = child.try_wait().map_err(|_| "web_request_failed")? {
                return Ok(status);
            }
            thread::sleep(Duration::from_millis(30));
        }
    })();
    if outcome.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let data = reader.join().map_err(|_| "web_read_failed")?;
    let status = outcome?;
    let bytes = data?;
    match status.code() {
        Some(0) => Ok(bytes),
        Some(63) => Err("web_limit".into()),
        Some(28) => Err("web_timeout".into()),
        _ => Err("web_request_failed".into()),
    }
}

fn pin(host: &str, answers: &[u8]) -> Result<String> {
    let mut first = None;
    for line in std::str::from_utf8(answers)
        .map_err(|_| "dns_failed")?
        .lines()
    {
        let ip: IpAddr = line
            .split_whitespace()
            .next()
            .ok_or("dns_failed")?
            .parse()
            .map_err(|_| "dns_failed")?;
        if !public(ip) {
            return Err("non_public_destination".into());
        }
        first.get_or_insert(ip);
    }
    let address = match first.ok_or("dns_failed")? {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => format!("[{ip}]"),
    };
    Ok(format!("{host}:443:{address}"))
}

fn response(mut bytes: Vec<u8>) -> Result<Vec<u8>> {
    let n = bytes.len().checked_sub(3).ok_or("web_request_failed")?;
    match &bytes[n..] {
        b"200" => {
            bytes.truncate(n);
            Ok(bytes)
        }
        [b'3', ..] => Err("redirect_denied".into()),
        status => Err(format!("web_http_{}", String::from_utf8_lossy(status))),
    }
}

pub(crate) fn fetch(name: &str, args: &Value, cancel: &AtomicBool) -> Result<Vec<u8>> {
    let url = target(name, args)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut cmd = Command::new("/usr/bin/curl");
    cmd.args([
        "--disable",
        "--silent",
        "--noproxy",
        "*",
        "--globoff",
        "--proto",
        "=https",
        "--max-redirs",
        "0",
        "--connect-timeout",
        "5",
        "--max-time",
        "15",
        "--max-filesize",
        &MAX_BYTES.to_string(),
        "--write-out",
        "%{http_code}",
    ]);
    if let Some(Host::Domain(host)) = url.host() {
        let mut dns = Command::new("/usr/bin/getent");
        dns.args(["ahosts", &format!("{host}.")]);
        let answers = run(
            dns,
            &[],
            MAX_TEXT,
            Instant::now() + Duration::from_secs(5),
            cancel,
        )?;
        cmd.arg("--resolve").arg(pin(host, &answers)?);
    }
    // Pass the path and query over stdin, never in the process listing.
    cmd.args(["--config", "-"]);
    let input = format!("url = \"{}\"\n", url.as_str());
    let bytes = response(run(cmd, input.as_bytes(), MAX_BYTES + 3, deadline, cancel)?)?;
    check(cancel, deadline)?;
    if name == "download_file" {
        return Ok(bytes);
    }
    let text = readable(&bytes, name == "web_search")?;
    check(cancel, deadline)?;
    Ok(text)
}

fn unescape(s: &str) -> String {
    let mut result = String::new();
    let mut parts = s.split('&');
    result.push_str(parts.next().unwrap_or_default());
    for part in parts {
        if let Some((entity, tail)) = part.split_once(';') {
            let code = match entity {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "apos" => Some('\''),
                "quot" => Some('"'),
                "nbsp" => Some(' '),
                _ if entity.starts_with("#x") => u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32),
                _ if entity.starts_with('#') => entity[1..].parse().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(c) = code.filter(|c| !c.is_control()) {
                result.push(c);
                result.push_str(tail);
                continue;
            }
        }
        result.push('&');
        result.push_str(part);
    }
    result
}

// Search result links are data for the caller. Never follow them automatically.
fn result_url(tag: &str) -> Option<String> {
    let (_, attr) = tag.split_once("href=")?;
    let quote = attr.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    let href = unescape(attr[1..].split_once(quote)?.0);
    if href.len() > 4096 {
        return None;
    }
    let mut link = Url::parse(SEARCH).ok()?.join(&href).ok()?;
    if matches!(
        link.host_str(),
        Some("duckduckgo.com" | "html.duckduckgo.com")
    ) {
        let value = link.query_pairs().find(|(k, _)| k == "uddg")?.1;
        link = Url::parse(&value).ok()?;
    }
    (matches!(link.scheme(), "http" | "https")
        && link.username().is_empty()
        && link.password().is_none())
    .then(|| link.to_string())
}

fn readable(bytes: &[u8], search: bool) -> Result<Vec<u8>> {
    let text = std::str::from_utf8(bytes).map_err(|_| "web_not_utf8")?;
    if text.contains('\0') {
        return Err("web_not_utf8".into());
    }
    let mut out = String::new();
    if search || text.trim_start().starts_with('<') {
        let mut hidden = None;
        let mut hits = 0;
        for chunk in text.split('<') {
            let Some((tag, body)) = chunk.split_once('>') else {
                continue;
            };
            let name = tag
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            if let Some(end) = &hidden {
                if end != &name {
                    continue;
                }
                hidden = None;
            } else if matches!(
                name.as_str(),
                "head" | "script" | "style" | "svg" | "noscript" | "select"
            ) {
                hidden = Some(format!("/{name}"));
                continue;
            }
            if search && name == "a" && tag.contains("result__a") {
                if let Some(link) = result_url(tag) {
                    out.push('\n');
                    out.push_str(&link);
                    out.push('\n');
                    hits += 1
                }
            }
            if search && hits == 0 {
                continue;
            }
            if matches!(
                name.as_str(),
                "br" | "br/" | "p" | "div" | "li" | "h1" | "h2" | "tr"
            ) && !out.ends_with('\n')
            {
                out.push('\n');
            }
            for word in unescape(body).split_whitespace() {
                if !out.ends_with('\n') && !out.is_empty() {
                    out.push(' ')
                }
                out.push_str(word);
            }
            if out.len() > MAX_TEXT {
                break;
            }
        }
        if search && hits == 0 {
            return Err("search_unavailable_or_empty".into());
        }
    } else {
        out.push_str(text);
    }
    let mut out = out.trim().to_owned();
    if out.len() > MAX_TEXT {
        let suffix = "\n[truncated]";
        let mut n = MAX_TEXT - suffix.len();
        while !out.is_char_boundary(n) {
            n -= 1
        }
        out.truncate(n);
        out.push_str(suffix);
    }
    Ok(out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_public_https() {
        for url in [
            "http://example.org",
            "file:///etc/hosts",
            "https://example.org:8080/a",
            "https://user:pass@example.org",
            "https://localhost/",
            "https://x.local",
            "https://example.org/\nunsafe",
            "https://127.1",
            "https://0x7f000001",
            "https://[::1]",
            "https://[::ffff:7f00:1]",
            "https://[fe80::1]",
            "https://[fc00::1]",
            "https://[2001:db8::1]",
            "https://[2002:7f00::1]",
            "https://[64:ff9b::a00:1]",
            "https://10.2.3.4",
            "https://172.31.0.1",
            "https://192.168.0.1",
            "https://169.254.169.254",
            "https://100.64.1.1",
            "https://230.0.0.1",
            "https://0.0.0.0",
        ] {
            assert!(validate("fetch_url", &json!({"url":url})).is_err(), "{url}");
        }
        for url in [
            "https://example.org:443/путь",
            "https://1.1.1.1/",
            "https://[2606:4700:4700::1111]/",
        ] {
            validate("download_file", &json!({"url":url})).unwrap();
        }
    }

    #[test]
    fn check_every_dns_result_before_pinning() {
        let host = "example.org";
        assert_eq!(
            pin(host, b"1.1.1.1 STREAM example.org.\n1.1.1.1 DGRAM").unwrap(),
            "example.org:443:1.1.1.1"
        );
        assert_eq!(
            pin(host, b"2606:4700:4700::1111 STREAM").unwrap(),
            "example.org:443:[2606:4700:4700::1111]"
        );
        assert!(pin(host, b"1.1.1.1 STREAM\n::1 DGRAM").is_err());
        assert!(pin(host, b"").is_err());
    }

    #[test]
    fn cancelled_before_any_lookup() {
        let args = json!({"query":"a & b"});
        let url = target("web_search", &args).unwrap();
        assert_eq!(url.as_str(), "https://html.duckduckgo.com/html/?q=a+%26+b");
        assert_eq!(
            fetch("web_search", &args, &AtomicBool::new(true)).unwrap_err(),
            "cancelled"
        );
    }

    #[test]
    fn status_and_byte_limits() {
        assert_eq!(response(b"abc\x00200".to_vec()).unwrap(), b"abc\x00");
        assert_eq!(response(b"abc302".to_vec()).unwrap_err(), "redirect_denied");
        assert!(response(b"abc404".to_vec()).is_err());
        assert!(readable(b"\xff", false).is_err());
        let clipped = readable("я".repeat(MAX_TEXT).as_bytes(), false).unwrap();
        assert!(clipped.len() <= MAX_TEXT);
        assert!(std::str::from_utf8(&clipped)
            .unwrap()
            .ends_with("[truncated]"));
        let mut cmd = Command::new("/usr/bin/printf");
        cmd.arg("12345");
        assert_eq!(
            run(
                cmd,
                &[],
                4,
                Instant::now() + Duration::from_secs(2),
                &AtomicBool::new(false)
            )
            .unwrap_err(),
            "web_limit"
        );
    }

    #[test]
    fn cancellation_and_timeout_reap_offline_process() {
        for cancel_early in [false, true] {
            let mut cmd = Command::new("/usr/bin/sleep");
            cmd.arg("3");
            let cancel = AtomicBool::new(false);
            let deadline =
                Instant::now() + Duration::from_millis(if cancel_early { 1000 } else { 50 });
            let error = thread::scope(|scope| {
                if cancel_early {
                    scope.spawn(|| {
                        thread::sleep(Duration::from_millis(40));
                        cancel.store(true, Ordering::Release)
                    });
                }
                run(cmd, &[], 100, deadline, &cancel).unwrap_err()
            });
            assert_eq!(
                error,
                if cancel_early {
                    "cancelled"
                } else {
                    "web_timeout"
                }
            );
        }
    }

    #[test]
    fn search_snippets_are_plain_text() {
        let page = r#"<html><head><style>hidden</style></head>
        <a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.org%2F">Ссылка &amp; текст</a>
        <div>Контекст &#65;</div><script>hidden</script></html>"#;
        let s = String::from_utf8(readable(page.as_bytes(), true).unwrap()).unwrap();
        assert_eq!(s, "https://example.org/\nСсылка & текст\nКонтекст A");
        assert!(readable(b"<html>bot challenge</html>", true).is_err());
    }
}
