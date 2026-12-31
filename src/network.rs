//! One synchronous connectivity check and optional Dr.COM login.
use crate::config::Config;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde_json::Value;
use std::{
    ffi::c_void,
    mem::size_of,
    net::{Ipv4Addr, SocketAddrV4, TcpStream, UdpSocket},
    ptr::{null, null_mut},
    thread,
    time::Duration,
};
use windows_sys::Win32::{
    NetworkManagement::{IpHelper::*, Ndis::IfOperStatusUp},
    Networking::{
        WinHttp::*,
        WinSock::{AF_INET, SOCKADDR_IN},
    },
};

#[derive(Default)]
pub struct Outcome {
    pub online: bool,
    pub attempted: bool,
    pub detail: String,
    pub ip: String,
    pub mac: String,
}

fn usable(ip: Ipv4Addr) -> bool {
    !ip.is_unspecified()
        && !ip.is_loopback()
        && !ip.is_link_local()
        && !matches!(ip.octets(), [198, 18 | 19, ..] | [192, 0, 2, _])
}

fn route_source(dst: SocketAddrV4) -> Option<Ipv4Addr> {
    // UDP connect selects a route without sending a packet.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect(dst).ok()?;
    match socket.local_addr().ok()?.ip() {
        std::net::IpAddr::V4(ip) if usable(ip) => Some(ip),
        _ => None,
    }
}

fn identity(route: Option<Ipv4Addr>) -> (String, String) {
    let mut bytes = 15 * 1024;
    let mut best = None;
    for _ in 0..3 {
        // Win64 adapter structures require 8-byte alignment. All linked nodes
        // returned by IP Helper live inside this buffer until traversal ends.
        let mut storage = vec![0u64; (bytes as usize).div_ceil(8)];
        let mut next = storage.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        unsafe {
            match GetAdaptersAddresses(AF_INET as u32, 0, null(), next, &mut bytes) {
                0 => (),
                111 => continue, // ERROR_BUFFER_OVERFLOW, retry with updated size
                _ => break,
            }
            while let Some(adapter) = next.as_ref() {
                next = adapter.Next;
                if adapter.OperStatus != IfOperStatusUp || adapter.PhysicalAddressLength != 6 {
                    continue;
                }
                let mac = &adapter.PhysicalAddress[..6];
                if mac == [0; 6] || mac[0] & 1 != 0 {
                    continue;
                }
                let mut row = MIB_IF_ROW2 {
                    InterfaceLuid: adapter.Luid,
                    ..Default::default()
                };
                // The low bit of InterfaceAndOperStatusFlags is HardwareInterface.
                if GetIfEntry2(&mut row) != 0 || row.InterfaceAndOperStatusFlags._bitfield & 1 == 0
                {
                    continue;
                }
                let mut addr = adapter.FirstUnicastAddress;
                while let Some(unicast) = addr.as_ref() {
                    addr = unicast.Next;
                    let sa = unicast.Address;
                    if sa.lpSockaddr.is_null()
                        || sa.iSockaddrLength < size_of::<SOCKADDR_IN>() as i32
                    {
                        continue;
                    }
                    let v4 = &*sa.lpSockaddr.cast::<SOCKADDR_IN>();
                    if v4.sin_family != AF_INET {
                        continue;
                    }
                    let ip = Ipv4Addr::from(v4.sin_addr.S_un.S_addr.to_ne_bytes());
                    if !usable(ip) {
                        continue;
                    }
                    let rank = (Some(ip) == route, ip.octets()[0] == 10, ip.is_private());
                    if best.as_ref().is_none_or(|(score, _, _)| rank > *score) {
                        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
                        best = Some((rank, ip.to_string(), hex));
                    }
                }
            }
        }
        break;
    }
    best.map(|(_, ip, mac)| (ip, mac)).unwrap_or_default()
}

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> Option<Self> {
        (!raw.is_null()).then(|| Self(raw))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn get(url: &str, timeout: i32, referer: Option<&str>) -> Option<(u32, String)> {
    if url.contains(['\0', '\r', '\n', '#']) {
        return None;
    }
    let url = wide(url);
    let mut parts = URL_COMPONENTS {
        dwStructSize: size_of::<URL_COMPONENTS>() as u32,
        dwHostNameLength: u32::MAX,
        dwUrlPathLength: u32::MAX,
        dwUserNameLength: u32::MAX,
        dwPasswordLength: u32::MAX,
        ..Default::default()
    };
    // Synchronous WinHTTP calls borrow these buffers only for the call. With
    // dwExtraInfoLength zero, the path includes the original query string.
    unsafe {
        if WinHttpCrackUrl(url.as_ptr(), 0, 0, &mut parts) == 0
            || parts.dwHostNameLength == 0
            || parts.dwUserNameLength != 0
            || parts.dwPasswordLength != 0
        {
            return None;
        }
        let flags = match parts.nScheme {
            WINHTTP_INTERNET_SCHEME_HTTP => 0,
            WINHTTP_INTERNET_SCHEME_HTTPS => WINHTTP_FLAG_SECURE,
            _ => return None,
        };
        let mut host =
            std::slice::from_raw_parts(parts.lpszHostName, parts.dwHostNameLength as usize)
                .to_vec();
        host.push(0);
        let path = if parts.dwUrlPathLength == 0 {
            null()
        } else {
            parts.lpszUrlPath
        };
        let agent = wide("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0.0.0 Safari/537.36");
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_NO_PROXY,
            null(),
            null(),
            0,
        ))?;
        if WinHttpSetTimeouts(session.0, timeout, timeout, timeout, timeout) == 0 {
            return None;
        }
        let connection = Handle::new(WinHttpConnect(session.0, host.as_ptr(), parts.nPort, 0))?;
        let referer = referer.map(wide);
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            null(),
            path,
            null(),
            referer.as_ref().map_or(null(), |s| s.as_ptr()),
            null(),
            flags | WINHTTP_FLAG_REFRESH,
        ))?;
        let disabled =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        let headers = wide("Accept: */*\r\nCache-Control: no-cache\r\nPragma: no-cache\r\n");
        if WinHttpSetOption(
            request.0,
            WINHTTP_OPTION_DISABLE_FEATURE,
            (&disabled as *const u32).cast(),
            4,
        ) == 0
            || WinHttpSendRequest(request.0, headers.as_ptr(), u32::MAX, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return None;
        }
        let mut status = 0u32;
        if WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut status as *mut u32).cast(),
            &mut 4,
            null_mut(),
        ) == 0
        {
            return None;
        }
        let mut body = [0u8; 8192];
        let mut used = 0;
        while used < body.len() {
            let mut read = 0;
            let remaining = &mut body[used..];
            if WinHttpReadData(
                request.0,
                remaining.as_mut_ptr().cast(),
                remaining.len() as u32,
                &mut read,
            ) == 0
            {
                return None;
            }
            if read == 0 {
                break;
            }
            used += read as usize;
        }
        let bytes = &body[..used];
        let text = std::str::from_utf8(bytes)
            .map(str::to_owned)
            .unwrap_or_else(|_| encoding_rs::GB18030.decode(bytes).0.into_owned());
        Some((status, text))
    }
}

fn seconds(value: &str, fallback: f64) -> f64 {
    value
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .unwrap_or(fallback)
}

fn timeout(cfg: &Config, section: &str, fallback: f64) -> i32 {
    (seconds(cfg.get(section, "timeout"), fallback) * 1000.0).clamp(1.0, i32::MAX as f64) as i32
}

fn probe_ok(status: u32, body: &str, expected: u32, contains: &str) -> bool {
    if status != expected || (300..400).contains(&status) {
        return false;
    }
    if status == 204 {
        return body.trim().is_empty() && contains.is_empty();
    }
    let text = body.to_lowercase();
    if !contains.is_empty() {
        return text.contains(&contains.to_lowercase());
    }
    !["eportal", "dr.com", "drcom", "10.9.1.3", "上网登录"]
        .iter()
        .any(|s| text.contains(s))
}

fn check(cfg: &Config) -> bool {
    let probes: Vec<_> = cfg
        .get("check", "probes")
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('|').map(str::trim);
            let url = fields.next()?;
            let scheme = url.split_once("://")?.0;
            if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
                return None;
            }
            let status = fields.next().and_then(|s| s.parse().ok()).unwrap_or(204);
            Some((url, status, fields.next().unwrap_or_default()))
        })
        .collect();
    let defaults = [
        ("http://connect.rom.miui.com/generate_204", 204, ""),
        (
            "http://www.msftconnecttest.com/connecttest.txt",
            200,
            "Microsoft Connect Test",
        ),
        ("http://www.baidu.com", 200, ""),
    ];
    let probes = if probes.is_empty() {
        &defaults[..]
    } else {
        &probes[..]
    };
    let rounds = cfg
        .get("check", "probe_rounds")
        .parse::<u32>()
        .unwrap_or(2)
        .max(1);
    let gap =
        Duration::from_secs_f64(seconds(cfg.get("check", "probe_gap"), 3.0).clamp(0.0, 86400.0));
    let ms = timeout(cfg, "check", 5.0).max(1000);
    for round in 0..rounds {
        if round > 0 {
            thread::sleep(gap);
        }
        for &(url, status, contains) in probes {
            if get(url, ms, None)
                .is_some_and(|(code, text)| probe_ok(code, &text, status, contains))
            {
                return true;
            }
        }
    }
    false
}

fn portal_json(raw: &str) -> Option<Value> {
    let text = raw.trim().trim_end_matches(';').trim_end();
    let json = if text.starts_with('{') {
        text
    } else {
        let (name, args) = text.split_once('(')?;
        let name = name.trim_end();
        if !name.is_empty()
            && !name.split('.').all(|part| {
                !part.is_empty()
                    && part.bytes().enumerate().all(|(i, c)| {
                        c.is_ascii_alphabetic()
                            || matches!(c, b'_' | b'$')
                            || (i > 0 && c.is_ascii_digit())
                    })
            })
        {
            return None;
        }
        args.strip_suffix(')')?.trim()
    };
    serde_json::from_str::<Value>(json)
        .ok()
        .filter(Value::is_object)
}

// Never forward URLs, response bodies or server-provided messages to status.
fn login_result(raw: &str) -> Result<(), &'static str> {
    let data = portal_json(raw).ok_or("无法解析门户响应")?;
    let result = &data["result"];
    let code = &data["ret_code"];
    let code = code.as_u64().or_else(|| code.as_str()?.trim().parse().ok());
    if code == Some(2)
        || result.as_u64() == Some(1)
        || result.as_str().is_some_and(|s| {
            matches!(
                s.trim().to_ascii_lowercase().as_str(),
                "1" | "ok" | "success"
            )
        })
    {
        return Ok(());
    }
    Err(match code {
        Some(1) => "账号或密码不对，请同时核对本机 IP",
        Some(3) => "系统繁忙",
        Some(4) => "门户未知错误，请核对本机 IP",
        Some(5) => "REQ_CHALLENGE 失败",
        Some(6) => "REQ_CHALLENGE 超时",
        Some(7) => "Radius 认证失败",
        Some(8) => "Radius 认证超时",
        Some(9) => "Radius 下线失败",
        Some(10) => "Radius 下线超时",
        Some(11) => "门户其他错误",
        Some(998) => "Portal 协议参数不全",
        _ => "认证失败",
    })
}

fn login_url(cfg: &Config, host: &str, port: u16, ip: &str, mac: &str) -> String {
    let path = cfg.get("portal", "login_path");
    let account = cfg.account();
    let params = [
        ("login_method", cfg.get("portal", "login_method")),
        ("user_account", account.as_str()),
        ("user_password", cfg.get("account", "password")),
        ("wlan_user_ip", ip),
        ("wlan_user_ipv6", ""),
        ("wlan_user_mac", mac),
        ("wlan_ac_ip", ""),
        ("wlan_ac_name", ""),
        ("jsVersion", cfg.get("portal", "js_version")),
    ];
    let mut url = format!("http://{host}:{port}{path}");
    let mut sep = if path.contains('?') { '&' } else { '?' };
    for (key, value) in params {
        url.push(sep);
        url.push_str(key);
        url.push('=');
        url.push_str(
            &utf8_percent_encode(value, NON_ALPHANUMERIC)
                .to_string()
                .replace("%20", "+"),
        );
        sep = '&';
    }
    url
}

pub fn run(cfg: &Config, force: bool, check_only: bool) -> Outcome {
    run_with(cfg, force, check_only, identity)
}

fn run_with(
    cfg: &Config,
    force: bool,
    check_only: bool,
    adapter: impl FnOnce(Option<Ipv4Addr>) -> (String, String),
) -> Outcome {
    let host = cfg.get("portal", "host").trim();
    let port = cfg.get("portal", "port").parse::<u16>().unwrap_or(801);
    let dst = host
        .parse::<Ipv4Addr>()
        .ok()
        .map(|ip| SocketAddrV4::new(ip, port));
    let (ip, mut mac) = adapter(dst.and_then(route_source));
    let manual = cfg.get("account", "mac").trim();
    if !manual.is_empty() {
        let normalized = manual.replace([':', '-'], "").to_ascii_lowercase();
        if normalized.len() == 12 && normalized.bytes().all(|b| b.is_ascii_hexdigit()) {
            mac = normalized;
        }
    }
    let mut out = Outcome {
        ip,
        mac,
        ..Default::default()
    };
    if check_only || !force {
        out.online = check(cfg);
        if check_only || out.online {
            out.detail = if out.online {
                "公网连接正常"
            } else {
                "公网探测未通过"
            }
            .into();
            return out;
        }
    }
    out.detail = if cfg.account().is_empty() || cfg.get("account", "password").is_empty() {
        String::from("请填写账号和密码")
    } else if out.ip.is_empty() {
        "未获取到本机物理网卡 IPv4 地址，跳过登录".into()
    } else if host.is_empty()
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        || !cfg.get("portal", "login_path").starts_with('/')
    {
        "门户地址配置无效".into()
    } else if dst.is_some_and(|addr| {
        TcpStream::connect_timeout(&addr.into(), Duration::from_secs(4)).is_err()
    }) {
        "校园网门户不可达，跳过登录".into()
    } else {
        out.attempted = true;
        let url = login_url(cfg, host, port, &out.ip, &out.mac);
        match get(
            &url,
            timeout(cfg, "portal", 8.0),
            Some(&format!("http://{host}/")),
        ) {
            None => "门户无响应".into(),
            Some((200, body)) => match login_result(&body) {
                Err(reason) => format!("登录失败，{reason}"),
                Ok(()) => {
                    thread::sleep(Duration::from_secs(2));
                    out.online = check(cfg);
                    if out.online {
                        "登录成功，公网校验通过"
                    } else {
                        "登录返回成功，但公网仍不通"
                    }
                    .into()
                }
            },
            Some((status, _)) => format!("门户返回 HTTP {status}"),
        }
    };
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
        path::Path,
    };

    fn fixture() -> (TcpListener, Config) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut cfg = Config::load(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("config.example.ini")
                .as_path(),
        )
        .unwrap();
        cfg.set("portal", "host", "127.0.0.1");
        cfg.set("portal", "port", &port.to_string());
        cfg.set("account", "username", "student");
        cfg.set("account", "password", "a&% +中");
        cfg.set("check", "probe_rounds", "1");
        cfg.set(
            "check",
            "probes",
            &format!("http://127.0.0.1:{port}/probe|200|hello"),
        );
        (listener, cfg)
    }

    fn respond(listener: &TcpListener, status: &str, body: &str) -> String {
        let mut stream = listener.accept().unwrap().0;
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut lines = BufReader::new(&stream).lines();
        let first = lines.next().unwrap().unwrap();
        for line in lines {
            if line.unwrap().is_empty() {
                break;
            }
        }
        write!(
            stream,
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        first
    }

    fn fake_adapter(_: Option<Ipv4Addr>) -> (String, String) {
        ("10.1.2.3".into(), "021122334455".into())
    }

    #[test]
    fn offline_then_login_and_verify() {
        let (server, cfg) = fixture();
        let worker = thread::spawn(move || {
            assert!(respond(&server, "200 OK", "eportal").starts_with("GET /probe "));
            drop(server.accept().unwrap()); // TCP reachability check
            let request = respond(&server, "200 OK", r#"dr1({"result":"1","msg":"student"});"#);
            assert!(request.starts_with("GET /eportal/?c=Portal&a=login&login_method=1"));
            assert!(request.contains("user_account=%2C0%2Cstudent&user_password="));
            assert!(request.contains("a%26%25+%2B%E4%B8%AD&wlan_user_ip=10"));
            assert!(request.contains("wlan_user_mac=021122334455"));
            assert!(respond(&server, "200 OK", "HELLO").starts_with("GET /probe "));
        });
        let outcome = run_with(&cfg, false, false, fake_adapter);
        assert!(outcome.online && outcome.attempted, "{}", outcome.detail);
        assert!(!outcome.detail.contains("student"));
        worker.join().unwrap();
    }

    #[test]
    fn no_redirect_or_login_in_check_only_mode() {
        let (server, cfg) = fixture();
        let worker = thread::spawn(move || {
            respond(&server, "302 Found\r\nLocation: /redirected", "");
            server
        });
        let outcome = run_with(&cfg, true, true, fake_adapter);
        assert!(!outcome.online && !outcome.attempted);
        let server = worker.join().unwrap();
        server.set_nonblocking(true).unwrap();
        assert_eq!(
            server.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    fn successful_probe_skips_login() {
        let (server, cfg) = fixture();
        let worker = thread::spawn(move || {
            respond(&server, "200 OK", "HELLO");
        });
        let outcome = run_with(&cfg, false, false, fake_adapter);
        assert!(outcome.online && !outcome.attempted);
        worker.join().unwrap();
    }

    #[test]
    fn login_success_requires_a_passing_probe() {
        let (server, cfg) = fixture();
        let worker = thread::spawn(move || {
            drop(server.accept().unwrap());
            respond(&server, "200 OK", r#"({"ret_code":"2"})"#);
            respond(&server, "200 OK", "login page");
        });
        let outcome = run_with(&cfg, true, false, fake_adapter);
        assert!(!outcome.online && outcome.attempted);
        assert!(outcome.detail.contains("公网仍不通"));
        worker.join().unwrap();
    }

    #[test]
    fn portal_and_adapter_filters() {
        assert!(login_result(r#"{"result":"Success"}"#).is_ok());
        assert!(login_result(r#"fn.x({"ret_code":1,"msg":"student"});"#)
            .unwrap_err()
            .contains("密码"));
        assert!(login_result("secret").is_err());
        assert!(!probe_ok(200, "Dr.COM", 200, ""));
        assert!(!probe_ok(204, "login", 204, ""));
        assert!(probe_ok(204, "", 204, ""));
        for ip in [
            "127.0.0.1",
            "198.19.0.1",
            "198.18.0.1",
            "169.254.1.2",
            "192.0.2.1",
        ] {
            assert!(!usable(ip.parse().unwrap()));
        }
        assert!(usable(Ipv4Addr::new(10, 1, 2, 3)));
    }
}
