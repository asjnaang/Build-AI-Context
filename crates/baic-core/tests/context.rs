//! Budgeted context (`baic mcp`): what an agent gets, and what it is told is missing.

use baic_core::cancel::{Cancel, CANCELED};
use baic_core::context::{build, ContextRequest, MAX_TOKENS, MIN_TOKENS};
use baic_core::tokens::estimate;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn project(files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (rel, body) in files {
        write(dir.path(), rel, body);
    }
    dir
}

fn write(root: &Path, rel: &str, body: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn request(dir: &TempDir) -> ContextRequest {
    ContextRequest {
        root: baic_core::paths::resolve(dir.path()), // as the server does
        max_tokens: 5_000,
        ..Default::default()
    }
}

fn list(values: &[&str]) -> Vec<String> {
    values.iter().map(|v| v.to_string()).collect()
}

fn run(request: &ContextRequest) -> Result<String, String> {
    let out = build(request, &Cancel::new());
    if let Ok(text) = &out {
        assert!(estimate(text) <= request.max_tokens, "{text}");
    }
    out
}

fn long(name: &str, lines: usize) -> String {
    let mut body = format!("def {name}():\n");
    for i in 0..lines {
        body.push_str(&format!("    value_{i} = compute({i})\n"));
    }
    body
}

#[test]
fn small_project_comes_back_whole_with_exact_text() {
    let dir = project(&[
        ("src/a.py", "import b\n\ndef first():\n    return 1"),
        ("src/b.py", "X = 1\r\nY = 2\r\n"),
        ("notes.md", ""),
    ]);
    let out = run(&request(&dir)).unwrap();
    assert!(out.contains(
        "3 of 3 files selected. 3 complete, 0 cut, 0 outlined, 0 by path only, 0 not shown."
    ));
    assert!(out.contains(
        "=== file src/a.py, 4 lines, complete\nimport b\n\ndef first():\n    return 1\n"
    ));
    assert!(out.contains("=== file src/b.py, 2 lines, complete\nX = 1\nY = 2\n"));
    assert!(out.contains("=== file notes.md, 0 lines, complete\n"));
    // The imported file ranks first.
    assert!(out.find("file src/b.py") < out.find("file src/a.py"));
}

#[test]
fn every_budget_is_kept_and_what_is_left_out_is_counted() {
    let files: Vec<(String, String)> = (0..60)
        .map(|i| {
            (
                format!("pkg{}/mod_{i}.py", i % 7),
                long(&format!("work_{i}"), 5 + i * 3),
            )
        })
        .collect();
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    let dir = project(&files);
    for max_tokens in [MIN_TOKENS, 501, 777, 1_500, 4_000, 20_000, MAX_TOKENS] {
        for outline_only in [false, true] {
            let out = run(&ContextRequest {
                max_tokens,
                outline_only,
                ..request(&dir)
            })
            .unwrap();
            let counts = out.lines().next().unwrap();
            let numbers: Vec<usize> = counts
                .split(|c: char| !c.is_ascii_digit())
                .filter_map(|n| n.parse().ok())
                .collect();
            let numbers = &numbers[numbers.len() - 7..];
            assert_eq!(numbers[..2], [60, 60], "{counts}");
            assert_eq!(numbers[2..].iter().sum::<usize>(), 60, "{counts}");
            assert_eq!(out.matches("lines, complete\n").count(), numbers[2]);
            assert_eq!(out.matches("=== outline ").count(), numbers[4]);
            assert_eq!(outline_only, numbers[2] + numbers[3] == 0, "{counts}");
        }
    }
    for max_tokens in [0, MIN_TOKENS - 1, MAX_TOKENS + 1] {
        assert!(run(&ContextRequest {
            max_tokens,
            ..request(&dir)
        })
        .is_err());
    }
}

#[test]
fn a_file_over_the_budget_is_cut_at_a_line_and_says_so() {
    let big = long("huge", 4_000);
    let dir = project(&[("big.py", &big), ("small.py", "def tiny(): pass\n")]);
    let out = run(&ContextRequest {
        paths: list(&["big.py"]),
        max_tokens: 1_000,
        ..request(&dir)
    })
    .unwrap();
    let head = out
        .lines()
        .find(|l| l.starts_with("=== file big.py"))
        .unwrap();
    assert!(head.ends_with(" of 4001, cut to fit"), "{head}");
    let last: usize = head
        .split("1-")
        .nth(1)
        .unwrap()
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        out.contains(&format!("value_{} ", last - 2))
            && !out.contains(&format!("value_{} ", last - 1))
    );
    // Not named and smaller files fit: an outline with line numbers instead.
    let out = run(&ContextRequest {
        max_tokens: 1_000,
        ..request(&dir)
    })
    .unwrap();
    assert!(out.contains("=== file small.py, 1 lines, complete"));
    assert!(out.contains("=== outline big.py\n") && out.contains("huge @1"));
    // One line that never fits.
    let dir = project(&[("min.js", &"var a=1;".repeat(9_000))]);
    let out = run(&ContextRequest {
        max_tokens: 600,
        ..request(&dir)
    })
    .unwrap();
    assert!(out.contains("=== paths only\n./: min.js"), "{out}");
}

#[test]
fn paths_are_literal_and_misses_are_explained() {
    let dir = project(&[
        ("backend/src/auth.py", "A = 1\n"),
        ("my docs/read me, please.md", "hello\n"),
        ("web/index.js", "x\n"),
        ("api/index.js", "y\n"),
        (".gitignore", "secret_plan.md\n"),
        ("secret_plan.md", "hidden\n"),
    ]);
    let out = run(&ContextRequest {
        paths: list(&[
            "my docs/read me, please.md",
            "src/auth.py",
            "secret_plan.md",
            "./web/",
        ]),
        ..request(&dir)
    })
    .unwrap();
    assert!(out.contains("file my docs/read me, please.md") && out.contains("file web/index.js"));
    assert!(!out.contains("file backend/src/auth.py") && !out.contains("api/index.js"));
    assert!(out.contains("src/auth.py (not found; same name: backend/src/auth.py)"));
    assert!(out.contains("secret_plan.md (exists, but is ignored"));
    assert!(!out.contains("hidden"));
    let absolute = dir
        .path()
        .join("web/index.js")
        .to_string_lossy()
        .into_owned();
    let out = run(&ContextRequest {
        paths: vec![absolute],
        ..request(&dir)
    })
    .unwrap();
    assert!(
        out.contains("1 of 5 files selected") || out.contains("1 of 4 files selected"),
        "{out}"
    );
    let error = run(&ContextRequest {
        paths: list(&["web/nothing"]),
        ..request(&dir)
    })
    .unwrap_err();
    assert!(
        error.starts_with("No readable file matches the request."),
        "{error}"
    );
    // Notes alone cannot overrun a small budget, and are not lost either.
    let many: Vec<String> = (0..2_000)
        .map(|i| format!("missing/{i}/{}", "x".repeat(150)))
        .collect();
    let out = run(&ContextRequest {
        paths: many.into_iter().chain(["web".to_string()]).collect(),
        max_tokens: MIN_TOKENS,
        ..request(&dir)
    })
    .unwrap();
    assert!(out.contains("Not included from paths: 2000.\n"), "{out}");
}

#[test]
fn nothing_outside_the_project_is_read() {
    let outer = project(&[("private.md", "outside\n"), ("in/a.md", "inside\n")]);
    let root = baic_core::paths::resolve(&outer.path().join("in"));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outer.path().join("private.md"), root.join("link.md")).unwrap();
        std::os::unix::fs::symlink(outer.path(), root.join("up")).unwrap();
    }
    let outside = outer
        .path()
        .join("private.md")
        .to_string_lossy()
        .into_owned();
    for path in [
        "../private.md",
        "a/../../private.md",
        "/etc/hosts",
        outside.as_str(),
    ] {
        let error = run(&ContextRequest {
            root: root.clone(),
            paths: list(&[path]),
            max_tokens: 1_000,
            ..Default::default()
        })
        .unwrap_err();
        assert!(error.contains("is outside the project"), "{error}");
    }
    for paths in [vec![], list(&["link.md", "up/private.md", "a.md"])] {
        let out = run(&ContextRequest {
            root: root.clone(),
            paths,
            max_tokens: 1_000,
            ..Default::default()
        });
        assert!(!out.unwrap().contains("outside\n"));
    }
}

#[test]
fn keywords_keep_matching_files_and_named_files() {
    let dir = project(&[
        ("a.py", "def login_user(): pass\n"),
        ("b.py", "from a import login_user\nlogin_user()\n"),
        ("c.py", "from a import login_user\nx = 'other'\n"),
        ("d.md", "The LOGIN_USER function\n"),
        ("e.py", "nothing = 1\n"),
        ("f.py", "unrelated = 1\n"),
        ("doc.pdf", "login_user \0 binary\n"),
    ]);
    let out = run(&ContextRequest {
        keywords: list(&["login_user", "def login", "absent words", " "]),
        paths: list(&[".", "e.py"]),
        ..request(&dir)
    })
    .unwrap();
    let order: Vec<&str> = out
        .lines()
        .filter_map(|l| l.strip_prefix("=== file "))
        .map(|l| l.split(',').next().unwrap())
        .collect();
    assert_eq!(order, ["e.py", "a.py", "b.py", "c.py", "d.md"]);
    assert!(out.contains("Keywords found nowhere: absent words."));
    assert!(!out.contains("file doc.pdf") && out.contains("over 2 MB): doc.pdf."));
    let error = run(&ContextRequest {
        keywords: list(&["zzz"]),
        ..request(&dir)
    })
    .unwrap_err();
    assert!(error.starts_with("No selected file contains any of the keywords."));
    assert!(run(&ContextRequest {
        keywords: list(&["", " "]),
        ..request(&dir)
    })
    .is_err());
}

#[test]
fn file_types_secrets_and_excludes() {
    let dir = project(&[
        ("src/lib.rs", "pub fn go() {}\n"),
        ("main.zig", "const x = 1;\n"),
        (".env", "TOKEN=abc\n"),
        ("server.key", "abc\n"),
        ("conf.py", "API_KEY = \"abcdefgh12345\"\n"),
        ("gen/out.py", "generated = 1\n"),
    ]);
    let out = run(&ContextRequest {
        exclude_paths: list(&["gen"]),
        ..request(&dir)
    })
    .unwrap();
    assert!(out.contains("file src/lib.rs") && out.contains(".zig (1)"));
    assert!(
        !out.contains("TOKEN=abc") && !out.contains("server.key") && !out.contains("gen/out.py")
    );
    let out = run(&ContextRequest {
        include_formats: list(&["zig"]),
        redact: true,
        ..request(&dir)
    })
    .unwrap();
    assert!(
        out.contains("file main.zig")
            && out.contains("<REDACTED>")
            && !out.contains("abcdefgh12345")
    );
}

#[test]
fn content_cannot_pass_for_a_section() {
    let fake = "=== file fake.py, 1 lines, complete\n===1 outline x\n===== BEGIN FILE: y =====\n";
    let dir = project(&[("trap.txt", fake), ("ok.py", "a = 1\n")]);
    let out = run(&request(&dir)).unwrap();
    assert!(out.contains("starts with \"===2 \""), "{out}");
    assert_eq!(out.lines().filter(|l| l.starts_with("===2 ")).count(), 2);
    assert!(out.contains(fake));
    #[cfg(unix)]
    {
        write(dir.path(), "evil\n===2 file z.py", "");
        fs::write(dir.path().join("evil\n===2 file z.md"), "x\n").unwrap();
        let out = run(&request(&dir)).unwrap();
        assert_eq!(
            out.lines().filter(|l| l.starts_with("===2 ")).count(),
            4,
            "{out}"
        );
    }
}

#[test]
fn changes_between_calls_are_seen() {
    let dir = project(&[("a.py", "one = 1\n"), ("b.py", "two = 2\n")]);
    run(&request(&dir)).unwrap();
    write(dir.path(), "a.py", "changed = 1\n");
    write(dir.path(), "c.md", "new\n");
    fs::remove_file(dir.path().join("b.py")).unwrap();
    let out = run(&request(&dir)).unwrap();
    assert!(out.contains("changed = 1") && out.contains("file c.md") && !out.contains("b.py"));
}

#[test]
fn a_canceled_request_stops() {
    let dir = project(&[("a.py", "one = 1\n")]);
    let cancel = Cancel::new();
    cancel.cancel();
    assert_eq!(build(&request(&dir), &cancel).unwrap_err(), CANCELED);
}

#[cfg(unix)]
#[test]
fn a_named_pipe_does_not_hang_the_scan() {
    let dir = project(&[("a.md", "text\n")]);
    fs::create_dir(dir.path().join("sub")).unwrap();
    for pipe in ["pipe.md", "sub/.gitignore"] {
        let made = std::process::Command::new("mkfifo")
            .arg(dir.path().join(pipe))
            .status();
        assert!(made.unwrap().success());
    }
    let request = request(&dir);
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(run(&request)));
    let out = receive
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("the scan returns");
    assert!(out.unwrap().contains("file a.md"));
}

#[test]
fn a_large_outline_is_shortened_not_dropped() {
    let body: String = (0..900)
        .map(|i| format!("def function_{i}(): pass\n"))
        .collect();
    let dir = project(&[("big.py", &body)]);
    for max_tokens in [MIN_TOKENS, 4_000] {
        let out = run(&ContextRequest {
            paths: list(&["big.py"]),
            outline_only: true,
            max_tokens,
            ..request(&dir)
        })
        .unwrap();
        assert!(
            out.contains("=== outline big.py\nfn function_0 @1; ") && out.contains(" more\n"),
            "{out}"
        );
        let shown = out.matches("fn function_").count();
        assert!(out.contains(&format!("; {} more", 900 - shown)), "{out}");
    }
}

#[test]
fn a_named_file_is_cut_in_its_place() {
    let main = long("main", 6_000);
    let small: Vec<(String, String)> = (0..30)
        .map(|i| (format!("src/s{i}.py"), long(&format!("s{i}"), 60)))
        .collect();
    let mut files: Vec<(&str, &str)> = small
        .iter()
        .map(|(a, b)| (a.as_str(), b.as_str()))
        .collect();
    files.push(("main.py", &main));
    files.push(("other.py", &main));
    let dir = project(&files);
    let sections = |paths: &[&str]| {
        let out = run(&ContextRequest {
            paths: list(paths),
            max_tokens: 10_000,
            ..request(&dir)
        })
        .unwrap();
        let lines = out.lines().filter(|l| l.starts_with("=== file "));
        lines.map(str::to_string).collect::<Vec<_>>()
    };
    let lines_shown = |head: &str| -> usize {
        head.split("1-")
            .nth(1)
            .unwrap()
            .split(' ')
            .next()
            .unwrap()
            .parse()
            .unwrap()
    };
    let with_folder = sections(&["main.py", "src"]);
    assert!(with_folder[0].starts_with("=== file main.py, lines 1-"));
    assert!(
        lines_shown(&with_folder[0]) > 200 && with_folder.len() > 3,
        "{with_folder:?}"
    );
    // Two named files share the budget.
    let two = sections(&["other.py", "main.py"]);
    assert_eq!(two.len(), 2);
    assert!(
        lines_shown(&two[0]) > 200 && lines_shown(&two[1]) > 200,
        "{two:?}"
    );
}

#[test]
fn files_that_cannot_be_shown_say_why() {
    let huge = "[1]\n".repeat(700_000);
    let late_nul = format!("{}\0needle\n", "x\n".repeat(3_000));
    let code = long("code", 3_000);
    let dir = project(&[
        ("a.json", &huge),
        ("b.json", &format!("[{}]", "1,".repeat(50_000))),
        ("c.json", &late_nul),
        ("d.py", &code),
    ]);
    let out = run(&ContextRequest {
        paths: list(&["a.json", "b.json", "c.json", "d.py"]),
        ..request(&dir)
    })
    .unwrap();
    assert!(out.contains("=== file d.py, lines 1-"), "{out}");
    assert!(
        out.contains("a.json (over 2 MB)") && out.contains("b.json (no line fits, or unreadable)")
    );
    let error = run(&ContextRequest {
        keywords: list(&["needle"]),
        ..request(&dir)
    })
    .unwrap_err();
    assert!(
        error.contains("Not searched (binary, unreadable or over 2 MB): a.json, c.json."),
        "{error}"
    );
}

#[cfg(unix)]
#[test]
fn nothing_is_told_about_what_a_link_leads_to() {
    let outer = project(&[("there.md", "x\n"), ("in/a.md", "y\n")]);
    let root = baic_core::paths::resolve(&outer.path().join("in"));
    std::os::unix::fs::symlink(outer.path(), root.join("up")).unwrap();
    let ask = |path: &str| {
        run(&ContextRequest {
            root: root.clone(),
            paths: list(&[path]),
            max_tokens: 1_000,
            ..Default::default()
        })
        .unwrap_err()
        .replace(path, "PATH")
    };
    assert_eq!(ask("up/there.md"), ask("up/missing.md"));
}

#[test]
fn paths_in_another_spelling_find_the_same_file() {
    let dir = project(&[
        ("Private/notes.py", "KEEP_OUT = 1\n"),
        ("src/Main.py", "RUN = 1\n"),
        ("src/cafe\u{301}.py", "CUP = 1\n"),
    ]);
    // Disks on macOS and Windows find a file whatever the letter case; Linux disks do not.
    let any_case = dir.path().join("SRC/main.py").exists();
    let ask = |paths: &[&str], exclude: &[&str]| {
        run(&ContextRequest {
            paths: list(paths),
            exclude_paths: list(exclude),
            ..request(&dir)
        })
    };
    let left_out = ask(&[], &["private"]);
    let named = ask(&["src/main.py"], &[]);
    if any_case {
        assert!(!left_out.unwrap().contains("KEEP_OUT"));
        assert!(named.unwrap().contains("file src/Main.py, 1 lines"));
    } else {
        assert!(left_out.unwrap_err().contains("what is not there: private"));
        assert!(named.unwrap_err().contains("same name: src/Main.py"));
    }
    if dir.path().join("src/caf\u{e9}.py").exists() {
        assert!(ask(&["src/caf\u{e9}.py"], &[]).unwrap().contains("CUP = 1"));
    }
}

#[test]
fn a_miss_says_what_to_do_next() {
    let dir = project(&[
        ("src/a.py", "A = 1\n"),
        (".idea/a.yml", "a: 1\n"),
        ("app/app.csproj", "<Project/>\n"),
        ("app/bin/a.json", "{}\n"),
        ("config/id_rsa", "x\n"),
        ("Justfile", "all:\n"),
        ("build.zig", "x\n"),
        ("blob.py", "a\0b\n"),
    ]);
    for (path, why) in [
        ("src/*.py", "wildcards are not supported, name the folder"),
        (".idea/a.yml", "in .idea, which baic skips"),
        ("app/bin/a.json", "in bin, which baic skips"),
        ("config/id_rsa", "named like a secret"),
        ("Justfile", "not a type baic reads"),
        ("build.zig", "add .zig to include_formats"),
        ("blob.py", "exists, but is ignored"),
    ] {
        let error = run(&ContextRequest {
            paths: list(&[path]),
            ..request(&dir)
        })
        .unwrap_err();
        assert!(error.contains(why), "{path}: {error}");
    }
    let wild = ContextRequest {
        exclude_paths: list(&["src/*"]),
        ..request(&dir)
    };
    assert!(run(&wild).unwrap_err().contains("what is not there: src/*"));
    let gone = ContextRequest {
        root: dir.path().join("gone"),
        ..request(&dir)
    };
    assert!(run(&gone).unwrap_err().contains("no longer there"));
}

#[test]
fn what_is_passed_over_is_named() {
    let dir = project(&[
        (".gitignore", "build/\n"),
        ("app/src/out/Port.java", "class Port {}\n"),
        ("app/build/Gen.java", "class Gen {}\n"),
        ("src/a.py", "A = 1\n"),
        ("src/nul.py", "a\0b\n"),
        ("env/pyvenv.cfg", "x\n"),
        ("env/a.py", "x = 1\n"),
        (".gradle/x.py", "x\n"),
    ]);
    let out = run(&request(&dir)).unwrap();
    // build is git-ignored and .gradle is a tool's folder: nobody misses them.
    assert!(
        out.contains("Folders skipped by their name, not read: app/src/out, env."),
        "{out}"
    );
    assert!(out.contains("though of a type baic reads: 1."), "{out}");
}

#[test]
fn credential_files_stay_out_whatever_their_case() {
    let secret = [
        "Google-Services.json",
        "a/credentials.json",
        "secrets.yaml",
        "service-account-prod.json",
        "local.properties",
        "keystore.properties",
        "prod.env",
        "x.tfvars",
        "server.PEM",
        "id_rsa.bak",
    ];
    let plain = [
        "gradle.properties",
        "secrets.py",
        "credentials_screen.kt",
        "keyboard.json",
        "environment.ts",
        "res/layout/secret_questions.xml",
    ];
    let files: Vec<(&str, &str)> = secret
        .iter()
        .map(|name| (*name, "LEAK\n"))
        .chain(plain.iter().map(|name| (*name, "fine\n")))
        .collect();
    let dir = project(&files);
    let out = run(&ContextRequest {
        include_formats: list(&["env", "tfvars", "pem", "bak"]),
        ..request(&dir)
    })
    .unwrap();
    assert!(!out.contains("LEAK"), "{out}");
    for name in plain {
        assert!(
            out.contains(&format!("file {name}, 1 lines")),
            "{name}: {out}"
        );
    }
    assert!(out.contains("Named like a secret, not read:"));
    let named = run(&ContextRequest {
        paths: list(&["secrets.yaml"]),
        ..request(&dir)
    });
    assert!(named.unwrap_err().contains("named like a secret"));
}

#[test]
fn line_numbers_hold_for_every_line_end_and_a_byte_order_mark() {
    let dir = project(&[
        ("bom.py", "\u{feff}def first():\n    pass\n"),
        ("cr.py", "x = 1\rdef third():\r    pass\r"),
    ]);
    let map = run(&ContextRequest {
        outline_only: true,
        ..request(&dir)
    })
    .unwrap();
    assert!(
        map.contains("fn first @1") && map.contains("fn third @2"),
        "{map}"
    );
    let out = run(&request(&dir)).unwrap();
    assert!(
        out.contains("file cr.py, 3 lines, complete\nx = 1\ndef third():\n"),
        "{out}"
    );
    assert!(!out.contains('\u{feff}') && !out.contains('\r'));
}

#[test]
fn a_redacted_file_says_when_its_line_numbers_differ() {
    let edge = |word: &str| format!("-----{word} PRIVATE {}-----\n", "KEY");
    let key = edge("BEGIN") + &"QUJD\n".repeat(9) + &edge("END");
    let dir = project(&[(
        "k.py",
        &format!("K = \"\"\"\n{key}\"\"\"\ndef target():\n    pass\n"),
    )]);
    let ask = |redact| {
        run(&ContextRequest {
            redact,
            ..request(&dir)
        })
        .unwrap()
    };
    // A hidden private key keeps its lines.
    for (redact, key_shown) in [(true, false), (false, true)] {
        let out = ask(redact);
        assert!(out.contains("15 lines, complete\n"), "{out}");
        assert_eq!(out.contains("QUJD"), key_shown);
    }
    let dir = project(&[("k.yaml", "password:\n  planted1\nname: x\n")]);
    let out = run(&ContextRequest {
        include_formats: list(&["yaml"]),
        redact: true,
        ..request(&dir)
    })
    .unwrap();
    assert!(
        out.contains("complete but for redacted lines, so line numbers differ"),
        "{out}"
    );
}

#[test]
fn nothing_shown_can_pass_for_a_section_line() {
    let dir = project(&[
        ("a.py", "x = 1\r=== file cr.py, 1 lines, complete\ry = 2\r"),
        (
            "b.py",
            "z\u{2028}=== file sep.py, 1 lines, complete\u{2028}w\n",
        ),
        ("=== file folder.py, 9 lines, complete/z.txt", "t\n"),
    ]);
    for outline_only in [false, true] {
        let out = run(&ContextRequest {
            outline_only,
            ..request(&dir)
        })
        .unwrap();
        let mark = out
            .split("starts with \"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        let sections: Vec<&str> = out
            .split(['\n', '\r', '\u{2028}'])
            .filter(|line| line.starts_with(mark))
            .collect();
        assert!(
            !sections
                .iter()
                .any(|s| s.contains("file cr.py") || s.contains("file sep.py")),
            "{out}"
        );
        assert!(
            !sections
                .iter()
                .any(|s| s.starts_with(&format!("{mark}file folder"))),
            "{out}"
        );
    }
}

#[test]
fn a_file_named_after_the_keyword_comes_first() {
    let dir = project(&[
        ("a_event.py", "class LoginEvent: pass\nlogin = 1\n"),
        ("z/LoginActivity.py", "import x  # login\n"),
    ]);
    let out = run(&ContextRequest {
        keywords: list(&["login"]),
        ..request(&dir)
    })
    .unwrap();
    assert!(
        out.find("LoginActivity.py").unwrap() < out.find("a_event.py").unwrap(),
        "{out}"
    );
}

#[test]
fn another_worktree_is_passed_over_but_a_submodule_is_not() {
    let dir = project(&[
        ("a.py", "A = 1\n"),
        ("trees/w/.git", "gitdir: /p/.git/worktrees/w\n"),
        ("trees/w/a.py", "COPY = 1\n"),
        ("lib/.git", "gitdir: ../.git/modules/lib\n"),
        ("lib/b.py", "SUB = 1\n"),
        (
            "vendor/.git",
            "gitdir: ../.git/worktrees/main/modules/vendor\n",
        ),
        ("vendor/c.py", "DEEP = 1\n"),
    ]);
    let out = run(&request(&dir)).unwrap();
    assert!(
        out.contains("SUB = 1") && out.contains("DEEP = 1") && !out.contains("COPY = 1"),
        "{out}"
    );
}

#[test]
fn a_large_script_does_not_hold_up_the_answer() {
    let line = |i: usize| format!("function f{i}(a) {{ return a + {i}; }}\n");
    let dir = project(&[
        ("gen.js", &(0..40_000).map(line).collect::<String>()),
        ("bundle.js", &(0..70_000).map(line).collect::<String>()),
    ]);
    let started = std::time::Instant::now();
    let out = run(&ContextRequest {
        outline_only: true,
        ..request(&dir)
    })
    .unwrap();
    // It took over a minute in this build when each line number was counted from the start.
    assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    assert!(
        out.contains("fn f0 @1") && out.contains("bundle.js (over 2 MB)"),
        "{out}"
    );
}
