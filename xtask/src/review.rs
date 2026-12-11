//! One-command local review: the deterministic half of a pull-request review.
//!
//! Each check runs on its own, reports one summary line, and a finding in any
//! of them makes the command fail. The point is that the same command runs
//! locally and in the `review` CI job, so there is one definition of "clean".
//!
//! Nothing here inspects the diff: it is a whole-tree gate, like `cargo test`.
//! `--fast` drops the checks that take longer than the edit-run loop, and
//! `--mutants <crate>` adds mutation testing for one crate.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_json::Value;

/// A check: a program to run and a parser for the findings it prints.
struct Tool {
    name: &'static str,
    program: String,
    args: Vec<String>,
    /// Extra environment for the child, e.g. the memory wrapper's properties.
    env: Vec<(String, String)>,
    /// Skipped by `--fast`: slow enough to break an edit-run loop.
    slow: bool,
    parse: fn(&str) -> Vec<String>,
}

enum Outcome {
    /// The binary is not on PATH.
    Missing,
    /// Deliberately not run (--fast, or an opt-in check not requested).
    Skipped(&'static str),
    Clean,
    Findings(Vec<String>),
}

fn lines_with_prefix(text: &str, prefix: &str) -> Vec<String> {
    text.lines()
        .filter(|line| line.starts_with(prefix))
        .map(|line| line.trim_end().to_string())
        .collect()
}

/// Parse a JSON document, tolerating the empty output a quiet tool prints when
/// it has nothing to say.
fn json_value(text: &str) -> Option<Value> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<Value>(trimmed).ok()
}

fn parse_fmt(text: &str) -> Vec<String> {
    // rustfmt prints one "Diff in <file> at line N:" per file that would change.
    lines_with_prefix(text, "Diff in ")
}

fn parse_clippy(text: &str) -> Vec<String> {
    // With -D warnings every lint is an error; drop the aggregate lines rustc
    // appends once, so the count stays "number of diagnostics".
    text.lines()
        .filter(|line| {
            line.starts_with("error: ")
                || line.starts_with("error[")
                || line.starts_with("warning: ")
        })
        .filter(|line| !line.starts_with("error: could not compile"))
        .filter(|line| !line.starts_with("error: aborting"))
        .map(|line| line.trim_end().to_string())
        .collect()
}

fn parse_deny(text: &str) -> Vec<String> {
    // Only deny-level lints are findings. `deny.toml` sets a few lints to
    // "warn" (duplicate crate versions, allowlist entries that matched
    // nothing); CI runs the same `cargo deny check` and tolerates them, so
    // counting them here would make this gate stricter than CI, which is the
    // split the stack exists to avoid. A non-zero exit is still always a
    // finding, whether or not a parser recognises the message.
    lines_with_prefix(text, "error[")
}

fn parse_audit(text: &str) -> Vec<String> {
    let Some(value) = json_value(text) else {
        return Vec::new();
    };
    value["vulnerabilities"]["list"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|entry| {
            let id = entry["advisory"]["id"].as_str().unwrap_or("?");
            let package = entry["package"]["name"].as_str().unwrap_or("?");
            let version = entry["package"]["version"].as_str().unwrap_or("?");
            let title = entry["advisory"]["title"].as_str().unwrap_or("");
            format!("{id} {package} {version}: {title}")
        })
        .collect()
}

fn parse_markdownlint(text: &str) -> Vec<String> {
    let Some(value) = json_value(text) else {
        return Vec::new();
    };
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            format!(
                "{}:{}: {}",
                item["fileName"].as_str().unwrap_or("?"),
                item["lineNumber"].as_u64().unwrap_or(0),
                item["ruleDescription"].as_str().unwrap_or("?"),
            )
        })
        .collect()
}

fn parse_actionlint(text: &str) -> Vec<String> {
    let Some(value) = json_value(text) else {
        return Vec::new();
    };
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            format!(
                "{}:{}:{}: {}",
                item["filepath"].as_str().unwrap_or("?"),
                item["line"].as_u64().unwrap_or(0),
                item["column"].as_u64().unwrap_or(0),
                item["message"].as_str().unwrap_or("?"),
            )
        })
        .collect()
}

fn parse_typos(text: &str) -> Vec<String> {
    // typos --format json emits one object per line, including files it
    // guessed were binary; only "typo" entries are findings.
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"].as_str() == Some("typo"))
        .map(|entry| {
            let typo = entry["typo"].as_str().unwrap_or("?");
            let corrections = entry["corrections"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(", ");
            format!(
                "{}:{}: {typo} -> {corrections}",
                entry["path"].as_str().unwrap_or("?"),
                entry["line_num"].as_u64().unwrap_or(0),
            )
        })
        .collect()
}

fn parse_shellcheck(text: &str) -> Vec<String> {
    let Some(value) = json_value(text) else {
        return Vec::new();
    };
    value["comments"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|comment| {
            format!(
                "{}:{}: {} [{}]",
                comment["file"].as_str().unwrap_or("?"),
                comment["line"].as_u64().unwrap_or(0),
                comment["message"].as_str().unwrap_or("?"),
                comment["code"].as_u64().unwrap_or(0),
            )
        })
        .collect()
}

fn parse_semgrep(text: &str) -> Vec<String> {
    let Some(value) = json_value(text) else {
        return Vec::new();
    };
    value["results"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|result| {
            format!(
                "{}:{}: {} ({})",
                result["path"].as_str().unwrap_or("?"),
                result["start"]["line"].as_u64().unwrap_or(0),
                result["extra"]["message"]
                    .as_str()
                    .unwrap_or("?")
                    .lines()
                    .next()
                    .unwrap_or("?"),
                result["check_id"].as_str().unwrap_or("?"),
            )
        })
        .collect()
}

fn parse_ruff(text: &str) -> Vec<String> {
    let Some(value) = json_value(text) else {
        return Vec::new();
    };
    value
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            format!(
                "{}:{}: {} [{}]",
                item["filename"].as_str().unwrap_or("?"),
                item["location"]["row"].as_u64().unwrap_or(0),
                item["message"].as_str().unwrap_or("?"),
                item["code"].as_str().unwrap_or("?"),
            )
        })
        .collect()
}

fn parse_mutants(text: &str) -> Vec<String> {
    // cargo-mutants prints "MISSED <file>:<line>:<col>: <description>" for each
    // mutant the test suite did not kill, and CAUGHT/TIMEOUT/UNVIABLE for the
    // rest. Only MISSED is a finding: the tests still pass with the code
    // broken.
    lines_with_prefix(text, "MISSED ")
}

fn shell_scripts(dir: &str) -> Vec<String> {
    let mut scripts = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return scripts;
    };
    let mut paths = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect::<Vec<_>>();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            if let Some(name) = path.to_str() {
                scripts.extend(shell_scripts(name));
            }
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("sh") {
            if let Some(name) = path.to_str() {
                scripts.push(name.to_string());
            }
        }
    }
    scripts
}

fn tools() -> Vec<Tool> {
    let mut checks = vec![
        Tool {
            name: "fmt",
            program: "cargo".into(),
            args: vec!["fmt".into(), "--all".into(), "--check".into()],
            env: Vec::new(),
            slow: false,
            parse: parse_fmt,
        },
        Tool {
            name: "clippy",
            program: "cargo".into(),
            args: vec![
                "clippy".into(),
                "--workspace".into(),
                "--all-targets".into(),
                "--".into(),
                "-D".into(),
                "warnings".into(),
            ],
            env: Vec::new(),
            slow: false,
            parse: parse_clippy,
        },
        Tool {
            name: "cargo-deny",
            program: "cargo".into(),
            args: vec!["deny".into(), "check".into()],
            env: Vec::new(),
            slow: false,
            parse: parse_deny,
        },
        Tool {
            name: "cargo-audit",
            program: "cargo".into(),
            args: vec![
                "audit".into(),
                "--json".into(),
                "--deny".into(),
                "unmaintained".into(),
            ],
            env: Vec::new(),
            slow: false,
            parse: parse_audit,
        },
        Tool {
            name: "markdownlint",
            program: "markdownlint".into(),
            args: vec![
                "--json".into(),
                "--config".into(),
                ".markdownlint.json".into(),
                "**/*.md".into(),
            ],
            env: Vec::new(),
            slow: false,
            parse: parse_markdownlint,
        },
        Tool {
            name: "actionlint",
            program: "actionlint".into(),
            args: vec!["-format".into(), "{{json .}}".into()],
            env: Vec::new(),
            slow: false,
            parse: parse_actionlint,
        },
        Tool {
            name: "typos",
            program: "typos".into(),
            args: vec!["--format".into(), "json".into()],
            env: Vec::new(),
            slow: false,
            parse: parse_typos,
        },
        Tool {
            name: "semgrep",
            program: "semgrep".into(),
            args: vec![
                "--config".into(),
                ".semgrep.yml".into(),
                "--metrics=off".into(),
                "--quiet".into(),
                "--json".into(),
                ".".into(),
            ],
            env: Vec::new(),
            slow: true,
            parse: parse_semgrep,
        },
        Tool {
            name: "ruff",
            program: "ruff".into(),
            args: vec![
                "check".into(),
                "tools/".into(),
                "--output-format".into(),
                "json".into(),
            ],
            env: Vec::new(),
            slow: false,
            parse: parse_ruff,
        },
    ];

    // shellcheck needs the file list, so it is built here rather than fixed.
    let scripts = shell_scripts("tools");
    if !scripts.is_empty() {
        let mut args = vec!["-f".to_string(), "json1".to_string()];
        args.extend(scripts);
        checks.push(Tool {
            name: "shellcheck",
            program: "shellcheck".into(),
            args,
            env: Vec::new(),
            slow: false,
            parse: parse_shellcheck,
        });
    }
    checks
}

fn run_tool(tool: &Tool) -> Outcome {
    let mut command = Command::new(&tool.program);
    command
        .args(&tool.args)
        .envs(tool.env.iter().map(|(key, value)| (key, value)));
    let output = match command.output() {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Outcome::Missing,
        Err(err) => {
            return Outcome::Findings(vec![format!("could not run {}: {err}", tool.program)]);
        }
    };
    outcome(
        output.status.success(),
        output.status.code(),
        &String::from_utf8_lossy(&output.stdout),
        &String::from_utf8_lossy(&output.stderr),
        tool.parse,
    )
}

/// Decide what a finished run means. A tool that exited non-zero but printed
/// nothing a parser recognises must not look clean: that is a tool that broke
/// (wrong version, bad config), not a tree that passed.
fn outcome(
    success: bool,
    code: Option<i32>,
    text: &str,
    stderr: &str,
    parse: fn(&str) -> Vec<String>,
) -> Outcome {
    // Some tools write their machine-readable report to stderr rather than
    // stdout (markdownlint --json does), so try both before deciding a failed
    // run printed nothing.
    let mut findings = parse(text);
    if findings.is_empty() && !stderr.is_empty() {
        findings = parse(stderr);
    }
    if !success && findings.is_empty() {
        let detail = stderr
            .lines()
            .chain(text.lines())
            .find(|line| !line.trim().is_empty())
            .unwrap_or("no output");
        findings.push(format!(
            "exited with {}: {detail}",
            code.map_or_else(|| "a signal".to_string(), |code| format!("status {code}")),
        ));
    }
    if findings.is_empty() {
        Outcome::Clean
    } else {
        Outcome::Findings(findings)
    }
}

/// The repository root: this crate is `<root>/xtask`.
fn repo_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask's manifest directory has a parent")
}

/// `tools/memrun.sh`, resolved from the repository root so the memory ceiling
/// applies to the mutants run no matter where `review` was started from.
fn memrun_program() -> String {
    repo_root().join("tools/memrun.sh").display().to_string()
}

fn mutants_tool(spec: &str) -> Result<Tool, String> {
    // A path is a file: `cargo mutants --file <path>`. Anything else is a
    // crate name. The callers guard against a whole-crate run unless the user
    // asked for it with --all.
    let mut args = vec!["cargo".to_string(), "mutants".to_string()];
    if Path::new(spec).extension().and_then(|ext| ext.to_str()) == Some("rs") {
        args.push("--file".to_string());
        args.push(spec.to_string());
    } else {
        args.push("-p".to_string());
        args.push(spec.to_string());
    }
    // One mutant at a time: the work is CPU-bound, so parallel mutants multiply
    // peak memory without improving throughput here. 75 s is the measured time
    // clock.rs needs for its slowest mutant.
    args.push("--timeout".to_string());
    args.push("75".to_string());
    args.push("--jobs".to_string());
    args.push("1".to_string());

    // Run through the wrapper so the cgroup ceiling applies by construction
    // instead of relying on whoever typed the command to remember it.
    let program = memrun_program();
    if !Path::new(&program).is_file() {
        return Err(format!(
            "mutants needs {program} for its memory ceiling; xtask was built \
             from a checkout without tools/memrun.sh"
        ));
    }
    Ok(Tool {
        name: "mutants",
        program,
        args,
        // Keep the scope alive when the ceiling kills one runaway mutant's
        // test process; otherwise systemd stops the scope and the rest of the
        // mutation run never happens.
        env: vec![(
            "UNKO_MEMRUN_PROPS".to_string(),
            "-p OOMPolicy=continue".to_string(),
        )],
        slow: true,
        parse: parse_mutants,
    })
}

pub fn usage() -> &'static str {
    r#"
review runs the deterministic review gates on the whole tree, one line per
tool: fmt, clippy, cargo-deny, cargo-audit, markdownlint, actionlint, typos,
shellcheck, semgrep and ruff. Each runs independently; the command exits
non-zero if any of them reports a finding, and a tool that is not installed is
reported as "skipped (not installed)" rather than passing.

  --fast                 skip the slow checks (semgrep, mutants)
  --mutants <file|--all> run cargo-mutants on one file, or on a whole crate
  --all                  allow --mutants to take a crate name

--mutants is off by default, and it refuses a crate name unless --all is given,
because it is slow: it rebuilds and re-tests once per mutant. Measured here,
unko-nes has 30,755 mutants and 44 seconds is spent merely enumerating them, so
a whole-crate run is an overnight job rather than a review step. Point it at a
file instead:

  cargo run -p xtask -- review --fast --mutants crates/unko-nes/src/clock.rs

It is worth the wait when reviewing tests, because it is the only check here
that reports a test which passes whether or not the code under it works -- the
defect a green build cannot see.

The run goes through tools/memrun.sh, so a cgroup memory ceiling applies by
construction (UNKO_MUTANTS_MEM_MAX, default 4G), with --jobs 1 and a 75-second
timeout per mutant. Its scope sets OOMPolicy=continue: when the ceiling kills
one runaway mutant's test process the scope stays up, cargo-mutants records
that mutant as failed and carries on, and the rest of the run completes. So a
mutant killed at the ceiling does not make review fail by itself -- only a
MISSED mutant does -- but it is still a finding, not noise: the mutated code
allocated unboundedly. Name it from mutants.out/caught.txt or the newest entry
under mutants.out/log/ (the kernel log says "oom_kill"); do not add
--exclude-re for that function, because excluding it hides the gap that made
it run away. cargo-mutants has no memory limit of its own, so this wrapper
ceiling is the only bound.
"#
}

struct Options {
    fast: bool,
    mutants: Option<String>,
    all: bool,
}

fn parse_flags(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        fast: false,
        mutants: None,
        all: false,
    };
    let mut rest = args.iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--fast" => options.fast = true,
            "--all" => options.all = true,
            "--mutants" => {
                let spec = rest.next().ok_or_else(|| {
                    String::from(
                        "--mutants needs a file, e.g. --mutants crates/unko-nes/src/clock.rs \
                         (or a crate name with --all)",
                    )
                })?;
                options.mutants = Some(spec.clone());
            }
            "-h" | "--help" => {
                println!("{}", usage().trim_start());
                return Err(String::new());
            }
            other => return Err(format!("unknown argument {other}\n{}", usage())),
        }
    }
    if options.all && options.mutants.is_none() {
        return Err(String::from("--all only applies with --mutants"));
    }
    Ok(options)
}

/// A crate name without --all is refused: the measured cost of a whole-crate
/// run is hours, and a flag that silently takes hours gets deleted by the first
/// person it inconveniences.
fn guard_mutants_spec(options: &Options) -> Result<(), String> {
    let Some(spec) = options.mutants.as_deref() else {
        return Ok(());
    };
    if options.all {
        return Ok(());
    }
    if Path::new(spec).extension().and_then(|ext| ext.to_str()) == Some("rs") {
        return Ok(());
    }
    Err(format!(
        "--mutants {spec} would mutate a whole crate and has to be asked for twice.\n\
         Measured on this tree: unko-nes has 30,755 mutants and `cargo mutants -p unko-nes --list`\n\
         alone takes 44 s, so a whole-crate run is an overnight job, not a review step.\n\
         Point it at a file instead:\n\
         \n  cargo run -p xtask -- review --mutants crates/unko-nes/src/clock.rs\n\
         \n\
         or add --all if you do mean the whole crate."
    ))
}

pub fn run(args: &[String]) -> Result<(), String> {
    let options = match parse_flags(args) {
        Ok(options) => options,
        Err(message) if message.is_empty() => return Ok(()),
        Err(message) => return Err(message),
    };

    if !Path::new("xtask").is_dir() || !Path::new("crates").is_dir() {
        return Err(String::from(
            "review must run from the repository root (xtask/ and crates/ not found)",
        ));
    }
    guard_mutants_spec(&options)?;

    let mut checks = tools();
    if let Some(spec) = options.mutants.as_deref() {
        checks.push(mutants_tool(spec)?);
    }

    println!("review: {} checks, whole tree", checks.len());
    if options.fast {
        println!("review: --fast, skipping the slow checks");
    }

    let mut failed = Vec::new();
    let mut skipped = Vec::new();
    for tool in &checks {
        let outcome = if options.fast && tool.slow {
            Outcome::Skipped("--fast")
        } else {
            eprintln!("review: running {}...", tool.name);
            run_tool(tool)
        };
        let verdict = match &outcome {
            Outcome::Missing => "skipped (not installed)".to_string(),
            Outcome::Skipped(reason) => format!("skipped ({reason})"),
            Outcome::Clean => "ok".to_string(),
            Outcome::Findings(findings) => {
                failed.push(tool.name);
                match findings.len() {
                    1 => "1 finding".to_string(),
                    count => format!("{count} findings"),
                }
            }
        };
        println!("  {:<12} {verdict}", tool.name);
        if let Outcome::Findings(findings) = &outcome {
            for finding in findings.iter().take(20) {
                println!("               {finding}");
            }
            if findings.len() > 20 {
                println!("               ... {} more", findings.len() - 20);
            }
        }
        if matches!(outcome, Outcome::Missing) {
            skipped.push(tool.name);
        }
    }

    if !skipped.is_empty() {
        println!(
            "review: not installed: {} (CI installs it, so CI is stricter than this run)",
            skipped.join(", ")
        );
    }
    if failed.is_empty() {
        println!("review: clean");
        return Ok(());
    }
    Err(format!(
        "review: {} of {} checks reported findings: {}",
        failed.len(),
        checks.len(),
        failed.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_runs_parse_to_no_findings() {
        // Quiet tools print nothing; a parser that treated that as a finding
        // would make every clean run red.
        assert!(parse_fmt("").is_empty());
        assert!(parse_typos("").is_empty());
        assert!(parse_ruff("").is_empty());
        assert!(parse_audit("not json").is_empty());
    }

    #[test]
    fn typos_jsonl_skips_binary_entries() {
        let text = concat!(
            "{\"type\":\"typo\",\"path\":\"./a.rs\",\"line_num\":3,\"typo\":\"colour\",",
            "\"corrections\":[\"color\"]}\n",
            "{\"type\":\"binary_file\",\"path\":\"x.png\"}\n",
        );
        let findings = parse_typos(text);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0], "./a.rs:3: colour -> color");
    }

    #[test]
    fn ruff_json_maps_each_result() {
        let text = r#"[{"filename":"tools/a.py","location":{"row":7},
            "message":"Undefined name `x`","code":"F821"}]"#;
        let findings = parse_ruff(text);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0], "tools/a.py:7: Undefined name `x` [F821]");
    }

    #[test]
    fn a_tool_that_failed_without_output_is_not_clean() {
        // This is the honesty rule: ruff exiting 1 with unparseable output is a
        // finding, not a pass.
        match outcome(false, Some(1), "", "", parse_ruff) {
            Outcome::Findings(findings) => {
                assert_eq!(findings.len(), 1);
                assert!(findings[0].starts_with("exited with status 1"));
            }
            _ => panic!("a failed tool must not be reported clean"),
        }
        assert!(matches!(
            outcome(true, Some(0), "", "", parse_ruff),
            Outcome::Clean
        ));
    }

    #[test]
    fn a_report_on_stderr_is_parsed() {
        // markdownlint --json writes its report to stderr. Parsing only stdout
        // made a real finding look like a tool failure.
        let stderr = r#"[{"fileName":"SCRATCH.md","lineNumber":3,
            "ruleDescription":"No space after hash on atx style heading"}]"#;
        match outcome(false, Some(1), "", stderr, parse_markdownlint) {
            Outcome::Findings(findings) => {
                assert_eq!(findings.len(), 1);
                assert_eq!(
                    findings[0],
                    "SCRATCH.md:3: No space after hash on atx style heading"
                );
            }
            _ => panic!("a stderr report must be counted as findings"),
        }
    }

    fn flag_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        let index = args.iter().position(|arg| arg == flag)?;
        args.get(index + 1).map(String::as_str)
    }

    #[test]
    fn mutants_run_goes_through_the_memory_wrapper() {
        // The ceiling is only real if every mutants run is spawned through
        // tools/memrun.sh, so assert the spawn path, not just the flags.
        let tool = mutants_tool("crates/unko-nes/src/clock.rs")
            .expect("tools/memrun.sh exists in this checkout");
        assert!(
            tool.program.ends_with("/tools/memrun.sh"),
            "program is {}",
            tool.program
        );
        assert_eq!(tool.args.first().map(String::as_str), Some("cargo"));
        assert_eq!(tool.args.get(1).map(String::as_str), Some("mutants"));
        assert_eq!(
            flag_value(&tool.args, "--file"),
            Some("crates/unko-nes/src/clock.rs")
        );
        assert_eq!(flag_value(&tool.args, "--timeout"), Some("75"));
        assert_eq!(flag_value(&tool.args, "--jobs"), Some("1"));
        assert_eq!(
            tool.env
                .iter()
                .find(|(key, _)| key == "UNKO_MEMRUN_PROPS")
                .map(|(_, value)| value.as_str()),
            Some("-p OOMPolicy=continue"),
            "a killed runaway must not tear down the whole scope"
        );
    }

    #[test]
    fn a_whole_crate_needs_all() {
        let options = Options {
            fast: true,
            mutants: Some(String::from("unko-nes")),
            all: false,
        };
        let message = guard_mutants_spec(&options).unwrap_err();
        assert!(message.contains("--all"));
        assert!(message.contains("30,755"));

        let mut allowed = Options {
            fast: true,
            mutants: Some(String::from("unko-nes")),
            all: true,
        };
        assert!(guard_mutants_spec(&allowed).is_ok());
        allowed.mutants = Some(String::from("crates/unko-nes/src/clock.rs"));
        allowed.all = false;
        assert!(guard_mutants_spec(&allowed).is_ok());
    }
}
