use super::*;
use clap::{Parser, Subcommand, ValueEnum};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[derive(Parser)]
struct Invocation {
    #[arg(long, global = true, default_value = "human")]
    output: Output,
    #[command(subcommand)]
    action: Action,
}
#[derive(Subcommand)]
enum Action {
    Init {
        #[arg(long, default_value = "toml")]
        format: Format,
    },
    #[command(name = "migrate:status")]
    Status,
    #[command(name = "migrate:fresh")]
    Fresh {
        #[arg(long)]
        confirm: bool,
    },
    Migrate {
        #[arg(long)]
        dry_run: bool,
    },
    #[command(name = "migrate:rollback")]
    Rollback {
        #[arg(long,default_value_t=1,value_parser=clap::value_parser!(u32).range(1..))]
        steps: u32,
    },
}
#[derive(ValueEnum, Clone)]
enum Format {
    Toml,
    Sql,
    Rust,
}
#[derive(ValueEnum, Clone)]
enum Output {
    Human,
    Json,
}

fn parse<'a>(name: &str, args: &'a [&'a str]) -> std::result::Result<Invocation, clap::Error> {
    let rest = args.strip_prefix(&[name]).unwrap_or(args);
    Invocation::try_parse_from(std::iter::once(name).chain(rest.iter().copied()))
}
#[test]
fn cargo_aliases_keep_preview_and_separate_output_from_authoring() -> Result {
    // Cargo inserts exactly one word, `db`; there is no second command name.
    {
        let name = "db";
        assert!(matches!(
            parse(name, &["init"])?.action,
            Action::Init {
                format: Format::Toml
            }
        ));
        assert!(matches!(
            parse(name, &[name, "migrate:status", "--output", "json"])?.action,
            Action::Status
        ));
        assert!(matches!(
            parse(name, &[name, "migrate:fresh", "--confirm"])?.action,
            Action::Fresh { confirm: true }
        ));
        let args = parse(
            name,
            &[name, "init", "--format", "rust", "--output", "json"],
        )?;
        assert!(matches!(
            (args.action, args.output),
            (
                Action::Init {
                    format: Format::Rust
                },
                Output::Json
            )
        ));
        assert!(matches!(
            parse(name, &[name, "migrate", "--dry-run"])?.action,
            Action::Migrate { dry_run: true }
        ));
        assert!(matches!(
            parse(name, &["migrate:rollback", "--steps", "2"])?.action,
            Action::Rollback { steps: 2 }
        ));
        assert!(parse(name, &["migrate:rollback", "--steps", "0"]).is_err());
        assert!(parse(name, &["migrate", "--format", "json"]).is_err());
        assert!(parse(name, &[name, name, "migrate"]).is_err());
    }
    Ok(())
}

#[derive(Debug, PartialEq)]
struct ResolvedConfig {
    connection: String,
    backend: String,
    migrations: PathBuf,
    environment: String,
    allow_destructive: bool,
}
fn resolve(path: &Path, cli: Option<&str>, env: Option<&str>) -> Result<ResolvedConfig> {
    let file = read_toml(path)?;
    validate("config", &file)?;
    let name = cli
        .or(env)
        .or(file["default_connection"].as_str())
        .ok_or("missing connection")?;
    let conn = file["connections"].get(name).ok_or("unknown connection")?;
    Ok(ResolvedConfig {
        connection: name.into(),
        backend: conn["backend"].as_str().ok_or("missing backend")?.into(),
        migrations: path
            .parent()
            .ok_or("missing directory")?
            .join(file["migrations"].as_str().unwrap_or("database/migrations")),
        environment: conn["environment"].as_str().unwrap_or("production").into(),
        allow_destructive: conn["allow_destructive"].as_bool().unwrap_or(false),
    })
}
#[test]
fn cli_then_environment_then_file_then_defaults() -> Result {
    let old = observations()?;
    let sources = &old["configuration"];
    assert_eq!(sources["os"], sources["support"]);
    assert_eq!(sources["dotenv"], sources["databasev1"]);
    assert_ne!(sources["os"], sources["dotenv"]);
    let path = root().join("fixtures/java-forge/migrater.toml");
    let local = resolve(&path, None, None)?;
    assert_eq!(local.connection, "local");
    assert_eq!(local.backend, "sqlite");
    assert_eq!(local.migrations, path.with_file_name("migrations"));
    let remote = resolve(&path, None, Some("remote"))?;
    assert_eq!(remote.environment, "production");
    assert_eq!(remote.backend, "postgres");
    assert!(!remote.allow_destructive);
    assert_eq!(resolve(&path, Some("local"), Some("remote"))?, local);
    assert!(resolve(&path, Some("unknown"), None).is_err());
    let scratch = tempfile::tempdir()?;
    let target = scratch.path().join("migrater.toml");
    let mut file: toml::Value = toml::from_str(&fs::read_to_string(&path)?)?;
    file.as_table_mut().unwrap().remove("migrations");
    fs::write(&target, toml::to_string(&file)?)?;
    assert_eq!(
        resolve(&target, None, None)?.migrations,
        scratch.path().join("database/migrations")
    );
    let mut data = read_toml(path)?;
    for key in ["url", "url_file", "password", "typo", "path"] {
        data["connections"]["remote"][key] = json!("sentinel");
        let error = validate("config", &data).unwrap_err().to_string();
        assert!(!error.contains("sentinel"));
        data["connections"]["remote"]
            .as_object_mut()
            .unwrap()
            .remove(key);
    }
    Ok(())
}
#[test]
fn drafts_reversible_and_irreversible_are_disjoint() -> Result {
    let mut m = json!({"format":1,"name":"delta","version":20261217000100_i64,"draft":true,"up":[],"down":[]});
    validate("migration-file", &m)?;
    m["draft"] = json!(false);
    assert!(
        validate("migration-file", &m).is_err(),
        "a finished migration needs an up side"
    );
    m.as_object_mut().unwrap().remove("draft");
    m["irreversible"] = json!("reason");
    assert!(validate("migration-file", &m).is_err());
    m["up"] = json!([{"op":"drop_table","table":"users"}]);
    validate("migration-file", &m)?;
    m["irreversible"] = json!(" ");
    assert!(validate("migration-file", &m).is_err());
    m.as_object_mut().unwrap().remove("irreversible");
    assert!(validate("migration-file", &m).is_err());
    m["down"] =
        json!([{"op":"create_table","table":"users","columns":[{"name":"id","type":"id"}]}]);
    validate("migration-file", &m)?;
    m["down"][0]["columns"][0]["typo"] = json!(true);
    assert!(validate("migration-file", &m).is_err());
    let mut short = json!({"format":1,"version":20251201005633_i64,"table":"users","columns":{"email":"string!unique","timestamps":true}});
    validate("migration-file", &short)?;
    short["version"] = json!(202612170001_i64);
    assert!(validate("migration-file", &short).is_err());
    let mut seed = json!({"format":1,"name":"demo","table":"users","rows":[{"name":"Example"}]});
    validate("seeder-file", &seed)?;
    seed["rows"] = json!([{}]);
    assert!(validate("seeder-file", &seed).is_err());
    Ok(())
}

fn sql_digest(bytes: &[u8]) -> Result<Vec<u8>> {
    let text = std::str::from_utf8(bytes)?;
    let decoded = text.strip_prefix('\u{feff}').unwrap_or(text);
    Ok(Sha256::digest(decoded.replace("\r\n", "\n")).to_vec())
}
#[test]
fn sql_decoding_strips_one_bom_and_normalizes_only_crlf() -> Result {
    let original = sql_digest(b"SELECT 'a';\n")?;
    assert_eq!(original, sql_digest("\u{feff}SELECT 'a';\r\n".as_bytes())?);
    for sql in [
        "\u{feff}\u{feff}SELECT 'a';\n",
        "SELECT 'a\u{feff}';\n",
        "SELECT 'a';\r",
        "SELECT 'b';\n",
        "SELECT 'a'; \n",
    ] {
        assert_ne!(original, sql_digest(sql.as_bytes())?);
    }
    assert!(sql_digest(&[0xff]).is_err());
    Ok(())
}

fn launch(depth: Option<&str>) -> Result<(&'static str, &'static str)> {
    if depth.is_some() {
        return Err("nested launch".into());
    }
    Ok(("1", "1"))
}
fn child(depth: &str, protocol: &str) -> Result {
    if (depth, protocol) != ("1", "1") {
        return Err("runner handshake".into());
    }
    Ok(())
}
fn frames(stream: &[Value]) -> Result {
    let mut hello = false;
    let mut limit = None;
    let mut count = 0;
    let mut ended = false;
    for frame in stream {
        validate("runner-frame", frame)?;
        if ended {
            return Err("frame after terminal".into());
        }
        match frame["type"].as_str() {
            Some("hello") if !hello => hello = true,
            Some("plan") if hello && limit.is_none() => limit = frame["count"].as_u64(),
            Some("step") if limit.is_some_and(|n| count < n) && frame["index"] == count + 1 => {
                count += 1
            }
            Some(kind @ ("report" | "error")) if hello => {
                let report = &frame["report"];
                validate("report", report)?;
                if (kind == "error") != (report["exit_code"] != 0) {
                    return Err("exit mismatch".into());
                }
                ended = true;
            }
            _ => return Err("frame sequence".into()),
        }
    }
    if !ended {
        return Err("truncated stream".into());
    }
    Ok(())
}
#[test]
fn first_child_only_and_single_terminal_report() -> Result {
    let mut request = json!({"protocol":1,"command":"migrate:status","connection":"local"});
    validate("runner-request", &request)?;
    request["url"] = json!("sentinel");
    assert!(validate("runner-request", &request).is_err());
    let (depth, protocol) = launch(None)?;
    child(depth, protocol)?;
    for bad in ["", "0", "2", "01"] {
        assert!(launch(Some(bad)).is_err());
        assert!(child(bad, protocol).is_err());
    }
    assert!(launch(Some(depth)).is_err());
    assert!(child(depth, "2").is_err());
    let hello = json!({"type":"hello","protocol":1});
    let step = json!({"type":"step","index":1});
    let end = json!({"type":"report","report":{"format":1,"command":"migrate","steps":[],"dry_run":true,"exit_code":0}});
    frames(&[
        hello.clone(),
        json!({"type":"plan","count":1}),
        step.clone(),
        end.clone(),
    ])?;
    assert!(frames(&[hello.clone(), step, end.clone()]).is_err());
    assert!(frames(std::slice::from_ref(&hello)).is_err());
    assert!(frames(&[hello, end.clone(), end]).is_err());
    assert!(frames(&[json!({"type":"hello","protocol":2})]).is_err());
    let codes = read_toml(root().join("contracts/exit-codes.toml"))?;
    let codes = codes["codes"].as_object().unwrap();
    assert_eq!(codes.len(), 9);
    assert_eq!(
        codes
            .values()
            .filter_map(Value::as_u64)
            .collect::<BTreeSet<_>>(),
        (0..=8).collect()
    );
    let guide = fs::read_to_string(root().join("docs/MIGRATER_IMPLEMENTATION_GUIDE.md"))?;
    for (name, code) in codes {
        assert!(guide.contains(&format!("| {code} | `{name}` |")));
    }
    Ok(())
}

pub(super) fn project_path(config: &Path) -> Result<PathBuf> {
    Ok(resolve(config, None, None)?.migrations)
}

#[test]
fn guide_examples_conform_to_the_published_schemas() -> Result {
    let guide = fs::read_to_string(root().join("docs/MIGRATER_IMPLEMENTATION_GUIDE.md"))?;
    for (heading, kind, count) in [("12.1", "config", 1), ("12.2", "migration-file", 3)] {
        let section = guide
            .split_once(&format!("### {heading} "))
            .ok_or("missing guide heading")?
            .1
            .split_once("### ")
            .ok_or("missing guide section")?
            .0;
        let examples: Vec<_> = section.split("```toml\n").skip(1).collect();
        assert_eq!(examples.len(), count);
        for example in examples {
            let (body, _) = example.split_once("```").ok_or("missing fence")?;
            validate(kind, &toml::from_str(body)?)?;
        }
    }
    Ok(())
}
