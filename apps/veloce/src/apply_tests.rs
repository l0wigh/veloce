//! The helper on binaries that are only files of a temporary folder, with a
//! service that is a list of what was asked of it.

use std::net::TcpListener;

use clap::Parser;

use super::*;

/// A program that starts: what `stage` asks of a binary.
const NEW: &str = "#!/bin/sh\nexit 0\n";

struct Fake {
    target: PathBuf,
    /// What each restart does.
    restarts: Vec<bool>,
    /// The version that answers, after each restart.
    running: Option<String>,
    /// The version each binary announces once started, by its content.
    announces: fn(&str) -> Option<&'static str>,
    done: Vec<String>,
}

impl Service for Fake {
    fn restart(&mut self) -> Result<()> {
        let binary = std::fs::read_to_string(&self.target).unwrap();
        self.done.push(format!("restart {binary:?}"));
        ensure!(
            self.restarts.is_empty() || self.restarts.remove(0),
            "refused"
        );
        self.running = (self.announces)(&binary).map(str::to_owned);
        Ok(())
    }

    fn reset_failed(&mut self) {
        self.done.push("reset-failed".into());
    }

    fn answers(&mut self, version: &str, _: Duration) -> bool {
        self.running.as_deref() == Some(version)
    }
}

fn folder(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veloce-apply-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// As `launch` leaves it: the old binary in place and aside, the new one staged.
fn prepared(test: &str) -> (Job, Fake) {
    let dir = folder(test);
    let job = Job {
        target: dir.join("veloce"),
        listen: "127.0.0.1:1".parse().unwrap(),
        version: "9.0.0".into(),
        previous: "1.0.0".into(),
        report: dir.join("report.json"),
    };
    std::fs::write(&job.target, "old").unwrap();
    std::fs::write(old(&job.target), "old").unwrap();
    std::fs::write(staged(&job.target), "new").unwrap();
    let fake = Fake {
        target: job.target.clone(),
        restarts: Vec::new(),
        running: Some("1.0.0".into()),
        announces: |binary| match binary {
            "new" => Some("9.0.0"),
            _ => Some("1.0.0"),
        },
        done: Vec::new(),
    };
    (job, fake)
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn the_new_binary_takes_its_place_and_the_old_one_goes_once_answered() {
    let (job, mut service) = prepared("success");
    apply(&job, &mut service);
    assert_eq!(read(&job.target), "new");
    assert_eq!(service.done, [r#"restart "new""#]);
    assert!(!old(&job.target).exists() && !staged(&job.target).exists());
    assert_eq!(take_report(&job.report), None);
}

#[test]
fn a_version_that_does_not_answer_gives_the_old_one_back() {
    for (test, announces) in [
        (
            "silent",
            (|b: &str| (b == "old").then_some("1.0.0")) as fn(&str) -> _,
        ),
        ("mislabelled", |b| {
            Some(if b == "old" { "1.0.0" } else { "8.0.0" })
        }),
    ] {
        let (job, mut service) = prepared(test);
        service.announces = announces;
        apply(&job, &mut service);
        assert_eq!(read(&job.target), "old", "{test}");
        assert_eq!(
            service.done,
            [r#"restart "new""#, "reset-failed", r#"restart "old""#],
            "{test}"
        );
        let failure = take_report(&job.report).unwrap();
        assert_eq!(failure.version, "9.0.0");
        // Read once.
        assert_eq!(take_report(&job.report), None);
    }
}

#[test]
fn a_restart_that_never_happens_leaves_the_old_server_at_work() {
    let (job, mut service) = prepared("refused");
    service.restarts = vec![false];
    apply(&job, &mut service);
    assert_eq!(read(&job.target), "old");
    assert_eq!(service.done, [r#"restart "new""#]);
    assert!(take_report(&job.report).is_some());
}

#[test]
fn nothing_is_touched_without_both_binaries() {
    for (test, missing) in [("no-old", "old"), ("no-new", "update")] {
        let (job, mut service) = prepared(test);
        std::fs::remove_file(sibling(&job.target, missing)).unwrap();
        apply(&job, &mut service);
        assert_eq!(read(&job.target), "old", "{test}");
        assert!(service.done.is_empty(), "{test}");
        assert!(take_report(&job.report).is_some(), "{test}");
    }
}

#[test]
fn a_helper_dead_after_the_rename_is_undone() {
    let (job, _) = prepared("died");
    std::fs::rename(staged(&job.target), &job.target).unwrap();
    restore(&job.target).unwrap();
    assert_eq!(read(&job.target), "old");
}

#[test]
fn restoring_without_the_old_binary_is_an_error() {
    let (job, _) = prepared("nothing-to-restore");
    std::fs::remove_file(old(&job.target)).unwrap();
    let refused = restore(&job.target).unwrap_err().to_string();
    assert!(refused.contains("veloce.old"), "{refused}");
    assert_eq!(read(&job.target), "old");
}

/// One test: a script just written cannot be run while another thread of the
/// test binary forks.
#[test]
fn launching_prepares_everything_and_undoes_it_when_the_helper_cannot_start() {
    let (mut job, _) = prepared("launch");
    job.target = folder("launch-target").join("veloce");
    std::fs::write(&job.target, "old").unwrap();
    std::fs::write(&job.report, "stale").unwrap();

    let refused = launch(&job, NEW.as_bytes(), |_, _| anyhow::bail!("no systemd-run"));
    assert!(refused.is_err());
    assert_eq!(read(&job.target), "old");
    assert!(!staged(&job.target).exists());

    let broken = launch(&job, b"#!/bin/sh\nexit 1\n", |_, _| panic!("started"));
    assert!(broken.is_err());
    assert_eq!(read(&job.target), "old");
    assert!(!staged(&job.target).exists());

    let mut started = None;
    launch(&job, NEW.as_bytes(), |helper, arguments| {
        started = Some((helper.to_owned(), arguments.to_vec()));
        Ok(())
    })
    .unwrap();
    let (helper, arguments) = started.unwrap();
    // The helper is the old binary, and the new one is not in place yet.
    assert_eq!(helper, old(&job.target));
    assert_eq!(read(&helper), "old");
    assert_eq!(read(&job.target), "old");
    assert_eq!(read(&staged(&job.target)), NEW);
    assert!(!job.report.exists());

    // What it is given is what it reads.
    let line = std::iter::once(OsString::from("veloce")).chain(arguments);
    let crate::Cli { command, .. } = crate::Cli::try_parse_from(line).unwrap();
    let crate::Cmd::ApplyUpdate(read_back) = command else {
        panic!("another command");
    };
    assert_eq!(format!("{read_back:?}"), format!("{job:?}"));
}

#[test]
fn the_version_is_read_from_health() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut request = [0; 1024];
            let read = stream.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..read]).into_owned();
            assert!(request.starts_with("GET /health HTTP/1.1\r\n"));
            assert!(!request.to_lowercase().contains("authorization"));
            let body = r#"{"veloce":"9.0.0"}"#;
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all((head + body).as_bytes());
        }
    });
    // Listening everywhere is asked on the loopback.
    let mut service = Systemd::new(SocketAddr::from(([0, 0, 0, 0], port)));
    assert!(service.answers("9.0.0", Duration::ZERO));
    assert!(!service.answers("1.0.0", Duration::ZERO));
}
