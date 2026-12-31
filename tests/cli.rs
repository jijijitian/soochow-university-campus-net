//! Exercise the packaged entry point without contacting a real portal.
use std::{
    fs,
    io::{Read, Write},
    net::TcpListener,
    process::Command,
    thread,
    time::{Duration, Instant},
};

#[test]
fn concurrent_checks_keep_all_log_records_and_do_not_submit_credentials() {
    let root = std::env::temp_dir().join(format!("校园网 v2 test {}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let config = root.join("config.ini");
    let original=format!("[account]\nusername = fake-user\npassword = fake-pass\n[check]\nprobe_rounds = 1\nprobes =\n    http://127.0.0.1:{port}/ok|204|\n[portal]\nhost = 127.0.0.1\nport = {port}\n");
    fs::write(&config, &original).unwrap();
    let logs = root.join("logs");
    fs::create_dir(&logs).unwrap();
    let live = logs.join("auto_login.log");
    let before = vec![b'x'; 1048576 - 7];
    fs::write(&live, &before).unwrap();
    let reader = fs::File::open(&live).unwrap();
    let mut jobs: Vec<_> = (0..4)
        .map(|_| {
            Command::new(env!("CARGO_BIN_EXE_campus-autologin"))
                .args(["--check", "--config"])
                .arg(&config)
                .spawn()
                .unwrap()
        })
        .collect();
    let end = Instant::now() + Duration::from_secs(12);
    let mut accepted = 0;
    while accepted < jobs.len() && Instant::now() < end {
        if let Ok((mut stream, _)) = listener.accept() {
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut buf = [0u8; 2048];
            let len = stream.read(&mut buf).unwrap();
            assert!(buf[..len].starts_with(b"GET /ok HTTP/"));
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .unwrap();
            accepted += 1;
        } else {
            thread::sleep(Duration::from_millis(10));
        }
    }
    drop(listener);
    for job in &mut jobs {
        assert!(job.wait().unwrap().success());
    }
    drop(reader);
    assert_eq!(accepted, 4);
    assert_eq!(fs::read(logs.join("auto_login.log.1")).unwrap(), before);
    let lines = fs::read_to_string(live).unwrap();
    assert_eq!(lines.lines().count(), 4);
    assert!(!lines.contains("fake-"));
    assert_eq!(fs::read_to_string(config).unwrap(), original);
    fs::remove_dir_all(root).unwrap();
}
