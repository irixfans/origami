use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use origami_protocol::*;
use serde_json::{json, Value};

fn samples() -> Vec<Request> {
    vec![
        Request::Ping {},
        Request::Status {},
        Request::Quit {},
        Request::SerialSend {
            line: "ioc3_a".into(),
            data: "ls\r".into(),
        },
        Request::SerialRead {
            line: "ioc3_a".into(),
            since: Some(7),
            max: Some(100),
        },
        Request::SerialList {},
        Request::WaitSerial {
            line: "ioc3_a".into(),
            pattern: "login:".into(),
            timeout_ms: 5000,
            since: None,
        },
        Request::Screenshot {
            head: 1,
            path: "/tmp/a.png".into(),
        },
        Request::CdromLoad {
            path: "/x.iso".into(),
            drive: Some("cd0".into()),
        },
        Request::CdromEject { drive: None },
        Request::Reset {},
        Request::PowerButton {},
        Request::Nmi {},
        Request::Pause {},
        Request::Resume {},
        Request::SetAudioMuted { muted: true },
        Request::Stop {
            clean: true,
            timeout: Some(30),
        },
        Request::Console {
            line: "a".into(),
            lease: true,
            from: Some(9),
        },
        Request::Lease { line: "a".into() },
        Request::Release { line: "a".into() },
        Request::BreakLease { line: "a".into() },
        Request::Cont {},
        Request::PortList {},
        Request::PortUnbind {
            name: "ioc3_b".into(),
        },
        Request::PortBind {
            name: "ioc3_b".into(),
            socket: "/tmp/dongle.sock".into(),
            protocol: "rfc2217".into(),
        },
        Request::Logs {
            stream: "runner".into(),
            since: Some(0),
            lines: Some(50),
        },
    ]
}

#[test]
fn every_verb_round_trips_and_maps_http_status() {
    let all = samples();
    assert_eq!(all.len(), Verb::ALL.len());
    for req in all {
        let line = req.to_line();
        let v: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["cmd"], req.verb().name());
        assert_eq!(Request::parse(line.as_bytes()).unwrap(), req, "{line}");
        assert_eq!(Verb::from_name(req.verb().name()), Some(req.verb()));
    }
    assert_eq!(ErrorKind::BadRequest.http_status(), 400);
    assert_eq!(ErrorKind::UnknownVerb.http_status(), 404);
    assert_eq!(ErrorKind::LeaseHeld.http_status(), 409);
    assert_eq!(ErrorKind::TooLarge.http_status(), 413);
    assert_eq!(ErrorKind::Unsupported.http_status(), 501);
    assert_eq!(ErrorKind::NotRunning.http_status(), 503);
    assert_eq!(ErrorKind::Timeout.http_status(), 504);
}

struct Echo {
    seen: Mutex<Vec<(u64, Verb)>>,
    closed: Mutex<Vec<u64>>,
    last_send: Mutex<String>,
}

impl Handler for Echo {
    fn engine(&self) -> String {
        "test".into()
    }
    fn verbs(&self) -> Vec<Verb> {
        Verb::ALL
            .iter()
            .copied()
            .filter(|v| *v != Verb::Nmi)
            .collect()
    }
    fn handle(&self, conn: &Conn, req: Request) -> Outcome {
        self.seen.lock().unwrap().push((conn.id, req.verb()));
        match req {
            Request::Status {} => {
                let _ = conn.events().send(&Event::StateChanged {
                    state: "running".into(),
                });
                Outcome::Reply(Reply::data(json!({"state": "running"})))
            }
            Request::SerialSend { data, .. } => {
                *self.last_send.lock().unwrap() = data;
                Outcome::Reply(Reply::ok())
            }
            Request::SerialRead { line, since, max } => Outcome::Reply(Reply::data(json!({
                "line": line,
                "since": since,
                "max": max,
            }))),
            Request::Stop { .. } => {
                Outcome::Reply(Reply::err(ErrorKind::NotRunning, "not running"))
            }
            Request::Console { .. } => Outcome::Raw(Reply::data(ConsoleData {
                start: 5,
                live_from: 3,
                leased: false,
                conn: 1,
            })),
            Request::Cont {} => Outcome::Reply(Reply::data(BootOffsetData { boot_offset: 42 })),
            _ => Outcome::Reply(Reply::ok()),
        }
    }
    fn screenshot_png(&self, head: u32) -> Result<Vec<u8>, Reply> {
        if head != 0 {
            return Err(Reply::err(ErrorKind::BadRequest, "bad head"));
        }
        Ok(b"\x89PNG\r\n\x1a\nfake".to_vec())
    }
    fn raw(&self, conn: &Conn, mut s: RawStream) {
        s.write_all(b"banner").unwrap();
        let mut buf = [0u8; 64];
        while let Ok(n) = s.read(&mut buf) {
            if n == 0 {
                break;
            }
            s.write_all(&buf[..n]).unwrap();
        }
        let _ = conn;
    }
    fn closed(&self, conn: &Conn) {
        self.closed.lock().unwrap().push(conn.id);
    }
}

fn start() -> (Server, Arc<Echo>) {
    let h = Arc::new(Echo {
        seen: Mutex::new(vec![]),
        closed: Mutex::new(vec![]),
        last_send: Mutex::new(String::new()),
    });
    (Server::bind("127.0.0.1:0", h.clone()).unwrap(), h)
}

const T: Duration = Duration::from_secs(5);

#[test]
fn openapi_and_http_endpoints_work() {
    let (srv, h) = start();
    let mut c = Client::connect(srv.local_addr().port(), T).unwrap();
    let spec = c.openapi().unwrap();
    assert_eq!(spec["openapi"], "3.1.0");
    assert!(spec["paths"].get("/v1/status").is_some());
    assert!(spec["paths"].get("/v1/events").is_some());
    assert!(spec["paths"].get("/v1/serial/{line}/ws").is_some());
    assert!(spec["paths"].get("/v1/screen/shot").is_some());

    // Raw HTTP/1.1 GET /openapi.json and GET /v1/status return HTTP 200 JSON.
    for path in ["/openapi.json", "/v1/status"] {
        let mut s = TcpStream::connect(srv.local_addr()).unwrap();
        s.set_read_timeout(Some(T)).unwrap();
        write!(
            s,
            "GET {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        let resp = HttpReader::new(s).read_response().unwrap().unwrap();
        assert_eq!(resp.status, 200, "{path}");
        assert_eq!(resp.header("content-type"), Some("application/json"));
        let _: Value = serde_json::from_slice(&resp.body).unwrap();
    }

    let png = c.screenshot_png(0).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert!(c.screenshot_png(2).is_err());

    let read = c
        .call_data(&Request::SerialRead {
            line: "ioc3_a".into(),
            since: Some(12),
            max: Some(64),
        })
        .unwrap();
    assert_eq!(read["line"], "ioc3_a");
    assert_eq!(read["since"], 12);
    assert_eq!(read["max"], 64);

    // Raw text body works for POST /v1/serial/{line}/send alongside JSON.
    let mut s = TcpStream::connect(srv.local_addr()).unwrap();
    s.set_read_timeout(Some(T)).unwrap();
    s.write_all(
        b"POST /v1/serial/console/send HTTP/1.1\r\nHost: localhost\r\nContent-Type: text/plain\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello",
    )
    .unwrap();
    let resp = HttpReader::new(s).read_response().unwrap().unwrap();
    assert_eq!(resp.status, 200);
    assert_eq!(*h.last_send.lock().unwrap(), "hello");
}

#[test]
fn ping_negotiates_verbs() {
    let (srv, _) = start();
    let mut c = Client::connect(srv.local_addr().port(), T).unwrap();
    let p = c.ping().unwrap();
    assert_eq!(p.protocol, PROTOCOL);
    assert_eq!(p.engine, "test");
    assert!(p.verbs.contains(&"console".to_string()));
    assert!(!p.verbs.contains(&"nmi".to_string()));
    assert!(c.offers(Verb::Console) && !c.offers(Verb::Nmi));
    assert!(matches!(
        c.call(&Request::Nmi {}),
        Err(ClientError::NotOffered(Verb::Nmi))
    ));
}

#[test]
fn server_refuses_unoffered_unknown_and_bad_http_requests() {
    let (srv, _) = start();
    let mut s = TcpStream::connect(srv.local_addr()).unwrap();
    s.set_read_timeout(Some(T)).unwrap();
    s.write_all(
        b"POST /v1/lifecycle/nmi HTTP/1.1\r\nHost: localhost\r\nContent-Length: 0\r\n\r\n\
          POST /v1/lifecycle/audio-mute HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}\
          GET /v1/nope HTTP/1.1\r\nHost: localhost\r\n\r\n\
          GET /v1/status HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    let mut r = HttpReader::new(s);
    let r1 = r.read_response().unwrap().unwrap();
    assert_eq!(r1.status, 501);
    let r2 = r.read_response().unwrap().unwrap();
    assert_eq!(r2.status, 400);
    let r3 = r.read_response().unwrap().unwrap();
    assert_eq!(r3.status, 404);
    let r4 = r.read_response().unwrap().unwrap();
    assert_eq!(r4.status, 200);
    let v: Value = serde_json::from_slice(&r4.body).unwrap();
    assert_eq!(v["data"]["state"], "running");
}

/// What browsers send for a page: a form or `fetch` post, a WebSocket, an
/// image, and a page whose own name was pointed at this computer.
#[test]
fn a_web_page_can_run_nothing() {
    let (srv, h) = start();
    let port = srv.local_addr().port();
    let ws = "Connection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
              Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n";
    let requests = [
        format!(
            "POST /v1/lifecycle/audio-mute HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
             Connection: keep-alive\r\nContent-Length: 14\r\n\
             Content-Type: text/plain;charset=UTF-8\r\nAccept: */*\r\n\
             Origin: https://page.example\r\nSec-Fetch-Site: cross-site\r\n\
             Sec-Fetch-Mode: no-cors\r\nSec-Fetch-Dest: empty\r\n\
             Referer: https://page.example/\r\n\r\n{{\"muted\":true}}"
        ),
        format!(
            "GET /v1/serial/console/ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{ws}\
             Origin: https://page.example\r\n\r\n"
        ),
        format!(
            "GET /v1/serial/console HTTP/1.1\r\nHost: localhost:{port}\r\n\
             Sec-Fetch-Site: cross-site\r\nSec-Fetch-Mode: no-cors\r\n\
             Sec-Fetch-Dest: image\r\n\r\n"
        ),
        format!("GET /v1/status HTTP/1.1\r\nHost: page.example:{port}\r\n\r\n"),
        format!("GET /v1/status HTTP/1.1\r\nHost: 127.0.0.1.page.example:{port}\r\n\r\n"),
        format!("GET /v1/status HTTP/1.1\r\nHost: localhost:{port}\r\nOrigin: null\r\n\r\n"),
    ];
    for request in &requests {
        let mut s = TcpStream::connect(srv.local_addr()).unwrap();
        s.set_read_timeout(Some(T)).unwrap();
        s.write_all(request.as_bytes()).unwrap();
        let resp = HttpReader::new(s).read_response().unwrap().unwrap();
        assert_eq!(resp.status, 400, "{request}");
        assert!(h.seen.lock().unwrap().is_empty(), "ran: {request}");
    }
}

/// A connection that opens with another protocol must not have a later part
/// of it read as commands.
#[test]
fn nothing_runs_after_binary_messages() {
    let (srv, h) = start();
    let stun = b"\x00\x01\x00\x08\x21\x12\xa4\x42abcdefghijkl\x00\x06\x00\x03a:b\x00";
    let tls = b"\x16\x03\x01\x00\x05\x01\x00\x00\x01\x00";
    let commands = [
        "{\"cmd\":\"status\"}\n",
        "GET /v1/status HTTP/1.1\r\nHost: localhost\r\n\r\n",
    ];
    for first in [&stun[..], &tls[..]] {
        for gap in ["", "\n", "\r\n\r\n"] {
            for command in commands {
                let mut s = TcpStream::connect(srv.local_addr()).unwrap();
                s.set_read_timeout(Some(T)).unwrap();
                s.write_all(&[first, gap.as_bytes(), command.as_bytes(), b"\r\n\r\n"].concat())
                    .unwrap();
                let mut reply = Vec::new();
                // The server may reset a connection it closes with input unread.
                if let Err(e) = s.read_to_end(&mut reply) {
                    assert_eq!(e.kind(), std::io::ErrorKind::ConnectionReset);
                }
                let reply = String::from_utf8_lossy(&reply);
                assert!(!reply.contains(" 200 "), "{gap:?} {command}: {reply}");
                assert!(
                    h.seen.lock().unwrap().is_empty(),
                    "ran after {gap:?}: {command}"
                );
            }
        }
    }
}

#[test]
fn a_local_program_is_still_served() {
    let (srv, h) = start();
    let port = srv.local_addr().port();
    for head in [
        // curl, and an address typed into a browser.
        format!("Host: 127.0.0.1:{port}\r\nUser-Agent: curl/8.20.0\r\nAccept: */*\r\n"),
        format!("Host: localhost:{port}\r\nSec-Fetch-Site: none\r\n"),
        format!("Host: [::1]:{port}\r\n"),
        "Host: LOCALHOST\r\n".into(),
        String::new(),
    ] {
        let mut s = TcpStream::connect(srv.local_addr()).unwrap();
        s.set_read_timeout(Some(T)).unwrap();
        write!(s, "GET /v1/status HTTP/1.1\r\n{head}\r\n").unwrap();
        let resp = HttpReader::new(s).read_response().unwrap().unwrap();
        assert_eq!(resp.status, 200, "{head}");
    }
    h.seen.lock().unwrap().clear();
    for (kind, status, runs) in [
        ("application/json", 200, 1),
        ("application/json; charset=utf-8", 200, 1),
        ("text/plain; a=application/json", 400, 0),
        ("application/x-www-form-urlencoded", 400, 0),
    ] {
        let mut s = TcpStream::connect(srv.local_addr()).unwrap();
        s.set_read_timeout(Some(T)).unwrap();
        write!(
            s,
            "POST /v1/lifecycle/audio-mute HTTP/1.1\r\nHost: localhost\r\n\
             Content-Type: {kind}\r\nContent-Length: 14\r\n\r\n{{\"muted\":true}}"
        )
        .unwrap();
        let resp = HttpReader::new(s).read_response().unwrap().unwrap();
        assert_eq!(resp.status, status, "{kind}");
        assert_eq!(h.seen.lock().unwrap().drain(..).count(), runs, "{kind}");
    }
}

#[test]
fn oversized_body_is_refused() {
    let (srv, _) = start();
    let mut s = TcpStream::connect(srv.local_addr()).unwrap();
    s.set_read_timeout(Some(T)).unwrap();
    let req = format!(
        "POST /v1/serial/console/send HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        MAX_BODY_BYTES + 1
    );
    let _ = s.write_all(req.as_bytes());
    let resp = HttpReader::new(s).read_response().unwrap().unwrap();
    assert_eq!(resp.status, 413);
}

#[test]
fn client_server_calls_and_sse_events() {
    let (srv, h) = start();
    let mut watcher = Client::connect(srv.local_addr().port(), T).unwrap();
    watcher.subscribe_events().unwrap();

    let mut c = Client::connect(srv.local_addr().port(), T).unwrap();
    c.ping().unwrap();
    let d = c.call_data(&Request::Status {}).unwrap();
    assert_eq!(d["state"], "running");
    assert_eq!(
        watcher.next_event(T).unwrap(),
        Some(Event::StateChanged {
            state: "running".into()
        })
    );
    match c.call_data(&Request::Stop {
        clean: true,
        timeout: None,
    }) {
        Err(ClientError::Remote {
            kind: ErrorKind::NotRunning,
            ..
        }) => {}
        other => panic!("{other:?}"),
    }
    let d: BootOffsetData =
        serde_json::from_value(c.call_data(&Request::Cont {}).unwrap()).unwrap();
    assert_eq!(d.boot_offset, 42);
    assert_eq!(h.seen.lock().unwrap().len(), 3);
}

#[test]
fn a_subscriber_gets_an_event_sent_right_after_it_subscribed() {
    let (srv, _h) = start();
    let events = srv.events();
    for _ in 0..200 {
        let mut watcher = Client::connect(srv.local_addr().port(), T).unwrap();
        watcher.subscribe_events().unwrap();
        let sent = Event::StateChanged {
            state: "running".into(),
        };
        events.send(&sent).unwrap();
        assert_eq!(watcher.next_event(T).unwrap(), Some(sent));
    }
}

#[test]
fn console_upgrades_to_websocket_frames() {
    let (srv, h) = start();
    let c = Client::connect(srv.local_addr().port(), T).unwrap();
    let (data, mut raw) = c.console("", false, None).unwrap();
    assert_eq!(data["start"], 5);
    let mut got = [0u8; 6];
    raw.read_exact(&mut got).unwrap();
    assert_eq!(&got, b"banner");
    raw.write_all(b"hello").unwrap();
    let mut echo = [0u8; 5];
    raw.read_exact(&mut echo).unwrap();
    assert_eq!(&echo, b"hello");
    drop(raw);
    for _ in 0..200 {
        if !h.closed.lock().unwrap().is_empty() {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("closed() never ran");
}

#[cfg(unix)]
#[test]
fn unix_control_supports_http_and_websocket_console() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("control.sock");
    let h = Arc::new(Echo {
        seen: Mutex::new(vec![]),
        closed: Mutex::new(vec![]),
        last_send: Mutex::new(String::new()),
    });
    let mut server = Server::bind_unix(&path, h).unwrap();
    let mut client = Client::connect_endpoint(0, Some(&path), T).unwrap();
    assert_eq!(client.ping().unwrap().engine, "test");
    assert_eq!(client.openapi().unwrap()["openapi"], "3.1.0");
    let (_, mut stream) = client.console("a", false, None).unwrap();
    let mut banner = [0; 6];
    stream.read_exact(&mut banner).unwrap();
    assert_eq!(&banner, b"banner");
    stream.write_all(b"hello").unwrap();
    let mut echo = [0; 5];
    stream.read_exact(&mut echo).unwrap();
    assert_eq!(&echo, b"hello");
    server.shutdown();
    assert!(!path.exists());
}

#[cfg(unix)]
#[test]
fn private_endpoint_does_not_fall_back_to_a_tcp_port() {
    let (srv, _) = start();
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing.sock");
    assert!(Client::connect_endpoint(srv.local_addr().port(), Some(&missing), T).is_err());
}

#[cfg(unix)]
#[test]
fn unix_control_shutdown_keeps_a_replacement_file() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("control.sock");
    let h = Arc::new(Echo {
        seen: Mutex::new(vec![]),
        closed: Mutex::new(vec![]),
        last_send: Mutex::new(String::new()),
    });
    let mut server = Server::bind_unix(&path, h).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, b"replacement").unwrap();
    server.shutdown();
    assert_eq!(std::fs::read(path).unwrap(), b"replacement");
}

#[cfg(unix)]
#[test]
fn unix_control_refuses_a_directory_writable_by_others() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
    let h = Arc::new(Echo {
        seen: Mutex::new(vec![]),
        closed: Mutex::new(vec![]),
        last_send: Mutex::new(String::new()),
    });
    assert!(Server::bind_unix(&dir.path().join("control.sock"), h).is_err());
}

#[test]
fn two_servers_on_one_handler_never_share_a_connection_id() {
    let (tcp, h) = start();
    let other = Server::bind("127.0.0.1:0", h.clone()).unwrap();
    let mut a = Client::connect(tcp.local_addr().port(), T).unwrap();
    let mut b = Client::connect(other.local_addr().port(), T).unwrap();
    a.call(&Request::Status {}).unwrap();
    b.call(&Request::Status {}).unwrap();
    let seen = h.seen.lock().unwrap();
    assert_ne!(seen[0].0, seen[1].0);
}

#[test]
fn server_shutdown_closes_connections() {
    let (mut srv, _) = start();
    let mut c = Client::connect(srv.local_addr().port(), T).unwrap();
    c.ping().unwrap();
    srv.shutdown();
    assert!(c.call(&Request::Status {}).is_err());
}

#[test]
fn timeout_poisons_the_client() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let _keep = std::thread::spawn(move || {
        let _s = l.accept();
        std::thread::sleep(Duration::from_secs(2));
    });
    let mut c = Client::connect(port, Duration::from_millis(100)).unwrap();
    let first = c.call(&Request::Status {});
    assert!(matches!(first, Err(ClientError::Timeout)), "{first:?}");
    let second = c.call(&Request::Status {});
    assert!(matches!(second, Err(ClientError::Closed)), "{second:?}");
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn connects_fail_promptly_on_a_full_backlog(connect: fn(&std::path::Path) -> bool) {
    use std::os::fd::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("control");
    let listener = UnixListener::bind(&path).unwrap();
    assert_eq!(unsafe { libc::listen(listener.as_raw_fd(), 0) }, 0);
    let _first = UnixStream::connect(&path).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let worker = std::thread::spawn(move || tx.send(connect(&path)).unwrap());
    let prompt_failure = rx.recv_timeout(Duration::from_millis(500));
    drop(listener);
    worker.join().unwrap();
    assert!(prompt_failure.unwrap());
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn identified_unix_connect_does_not_block_on_a_full_backlog() {
    connects_fail_promptly_on_a_full_backlog(|path| {
        Client::connect_unix_peer(path, std::process::id(), Duration::from_millis(100)).is_err()
    });
}

#[cfg(any(target_os = "linux", target_os = "android"))]
#[test]
fn unix_connect_does_not_block_on_a_full_backlog() {
    connects_fail_promptly_on_a_full_backlog(|path| {
        Client::connect_unix(path, Duration::from_millis(100)).is_err()
    });
}

/// A server that answers and closes at once leaves its last bytes to read.
#[cfg(unix)]
#[test]
fn a_timeout_can_be_set_after_the_peer_has_closed() {
    let (ours, mut peer) = std::os::unix::net::UnixStream::pair().unwrap();
    peer.write_all(b"last").unwrap();
    drop(peer);
    let mut stream = Stream::Unix(ours);
    stream.set_read_timeout(None).unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(1)))
        .unwrap();
    let mut got = String::new();
    stream.read_to_string(&mut got).unwrap();
    assert_eq!(got, "last");
}

#[cfg(unix)]
#[test]
fn bind_unix_leaves_no_temp_files_and_refuses_existing_socket() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("control.sock");
    let h = Arc::new(Echo {
        seen: Mutex::new(vec![]),
        closed: Mutex::new(vec![]),
        last_send: Mutex::new(String::new()),
    });
    let mut server = Server::bind_unix(&path, h.clone()).unwrap();
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, ["control.sock"]);

    let err = match Server::bind_unix(&path, h) {
        Ok(_) => panic!("existing socket must fail with AddrInUse"),
        Err(err) => err,
    };
    assert_eq!(err.kind(), std::io::ErrorKind::AddrInUse);
    let entries: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, ["control.sock"]);
    server.shutdown();
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

/// A guest command that ends only once its client is gone.
struct Stuck(std::sync::mpsc::Sender<bool>);

impl Handler for Stuck {
    fn engine(&self) -> String {
        "test".into()
    }
    fn handle(&self, _conn: &Conn, _req: Request) -> Outcome {
        Outcome::Reply(Reply::ok())
    }
    fn guest_exec(&self, params: GuestExecParams) -> Result<Value, Reply> {
        self.0.send(false).unwrap();
        let until = std::time::Instant::now() + T;
        while !params.watch.gone.load(std::sync::atomic::Ordering::Acquire) {
            if std::time::Instant::now() >= until {
                return Ok(json!(null));
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.0.send(true).unwrap();
        Ok(json!(null))
    }
}

#[test]
fn a_guest_command_learns_that_its_client_hung_up() {
    let (tx, rx) = std::sync::mpsc::channel();
    let srv = Server::bind("127.0.0.1:0", Arc::new(Stuck(tx))).unwrap();
    let mut s = TcpStream::connect(srv.local_addr()).unwrap();
    let body = r#"{"command":"x"}"#;
    write!(
        s,
        "POST /v1/guest/exec HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    rx.recv_timeout(T).unwrap();
    drop(s);
    assert_eq!(rx.recv_timeout(T * 2), Ok(true));
}
