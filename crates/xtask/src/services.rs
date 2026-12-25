//! Starts and stops local database servers for development and the
//! service suites: `cargo xtask services up|down|env`. Each server runs
//! from binaries on PATH, in `target/services/<name>`, listening on
//! 127.0.0.1 only. The URLs are written to `target/services/env`.
use std::fs;
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::{Result, say};

const ROOT: &str = "target/services";

/// A server name, the variable its URL goes in, and how to start it.
type Start = (
    &'static str,
    &'static str,
    fn(&Path) -> Result<Option<String>>,
);

fn free_port() -> Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

fn have(binary: &str) -> bool {
    Command::new(binary)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn wait_for(port: u16) -> Result {
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(format!("nothing listened on port {port} within 60s").into())
}

/// Some filesystems skip entries while a directory is being emptied, so
/// `DirectoryNotEmpty` is worth a few more passes.
fn remove(dir: &Path) -> Result {
    for _ in 0..5 {
        match fs::remove_dir_all(dir) {
            Err(error) if error.kind() == std::io::ErrorKind::DirectoryNotEmpty => {}
            other => return Ok(other?),
        }
    }
    Ok(fs::remove_dir_all(dir)?)
}

fn exec(command: &mut Command) -> Result {
    let output = command.output()?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{:?} failed: {}",
            command.get_program(),
            String::from_utf8_lossy(&output.stderr)
        )
        .into())
    }
}

fn postgres(dir: &Path) -> Result<Option<String>> {
    if !have("initdb") || !have("pg_ctl") {
        return Ok(None);
    }
    let data = dir.join("data");
    if !data.exists() {
        exec(
            Command::new("initdb")
                .args(["-U", "postgres", "--auth=trust", "-E", "UTF8", "-D"])
                .arg(&data),
        )?;
    }
    let port = free_port()?;
    exec(
        Command::new("pg_ctl")
            .arg("-D")
            .arg(&data)
            .arg("-l")
            .arg(dir.join("log"))
            .arg("-o")
            .arg(format!(
                "-p {port} -c listen_addresses=127.0.0.1 -c unix_socket_directories=''"
            ))
            .arg("start"),
    )?;
    wait_for(port)?;
    Ok(Some(format!(
        "postgres://postgres@127.0.0.1:{port}/postgres"
    )))
}

fn mysql(dir: &Path) -> Result<Option<String>> {
    if !have("mysqld") {
        return Ok(None);
    }
    let data = dir.join("data");
    if !data.exists() {
        exec(
            Command::new("mysqld")
                .arg("--initialize-insecure")
                .arg(format!("--datadir={}", data.display())),
        )?;
    }
    let port = free_port()?;
    let child = Command::new("mysqld")
        .arg(format!("--datadir={}", data.display()))
        .arg(format!("--port={port}"))
        .arg("--bind-address=127.0.0.1")
        .arg("--mysqlx=OFF")
        .arg(format!("--socket={}", dir.join("s").display()))
        .arg(format!("--pid-file={}", dir.join("pid").display()))
        .stdout(Stdio::null())
        .stderr(fs::File::create(dir.join("log"))?)
        .spawn()?;
    fs::write(dir.join("child"), child.id().to_string())?;
    wait_for(port)?;
    Ok(Some(format!("mysql://root@127.0.0.1:{port}/mysql")))
}

fn mongodb(dir: &Path, replica: bool) -> Result<Option<String>> {
    if !have("mongod") {
        return Ok(None);
    }
    // A replica set remembers its members' ports; start from empty data.
    let data = dir.join("data");
    if data.exists() {
        remove(&data)?;
    }
    fs::create_dir_all(&data)?;
    let port = free_port()?;
    let mut command = Command::new("mongod");
    command
        .arg("--dbpath")
        .arg(&data)
        .args([
            "--bind_ip",
            "127.0.0.1",
            "--port",
            &port.to_string(),
            "--fork",
            "--logpath",
        ])
        .arg(dir.join("log"))
        .arg("--pidfilepath")
        .arg(dir.join("pid"));
    if replica {
        command.args(["--replSet", "rs0"]);
    }
    exec(&mut command)?;
    wait_for(port)?;
    if replica {
        exec(Command::new("mongosh").args([
            "--quiet",
            &format!("mongodb://127.0.0.1:{port}/?directConnection=true"),
            "--eval",
            &format!("try {{ rs.status() }} catch (e) {{ rs.initiate({{_id: 'rs0', members: [{{_id: 0, host: '127.0.0.1:{port}'}}]}}) }}; while (!db.hello().isWritablePrimary) {{ sleep(200) }}"),
        ]))?;
        return Ok(Some(format!(
            "mongodb://127.0.0.1:{port}/migrater?replicaSet=rs0&directConnection=true"
        )));
    }
    Ok(Some(format!("mongodb://127.0.0.1:{port}/migrater")))
}

fn stop(dir: &Path) {
    if let Ok(pid) =
        fs::read_to_string(dir.join("pid")).or_else(|_| fs::read_to_string(dir.join("child")))
    {
        let _ = Command::new("kill")
            .arg(pid.split_whitespace().next().unwrap_or_default())
            .status();
    }
    if dir.join("data/postmaster.pid").exists() {
        let _ = Command::new("pg_ctl")
            .arg("-D")
            .arg(dir.join("data"))
            .args(["stop", "-m", "fast"])
            .status();
    }
}

pub(crate) fn run(action: &str) -> Result {
    // Absolute: servers resolve relative paths against their own install directory.
    let root = std::env::current_dir()?.join(ROOT);
    match action {
        "up" => {
            let mut env = String::new();
            let starts: [Start; 4] = [
                ("postgres", "MIGRATER_TEST_POSTGRES_URL", postgres),
                ("mysql", "MIGRATER_TEST_MYSQL_URL", mysql),
                ("mongodb-rs", "MIGRATER_TEST_MONGODB_URL", |d| {
                    mongodb(d, true)
                }),
                (
                    "mongodb-standalone",
                    "MIGRATER_TEST_MONGODB_STANDALONE_URL",
                    |d| mongodb(d, false),
                ),
            ];
            for (name, variable, start) in starts {
                let dir = root.join(name);
                fs::create_dir_all(&dir)?;
                match start(&dir)? {
                    Some(url) => {
                        say(&format!("{name}: {url}"));
                        env += &format!("export {variable}='{url}'\n");
                    }
                    None => say(&format!("{name}: server binary not on PATH; not started")),
                }
            }
            fs::write(root.join("env"), env)?;
            say(&format!(
                "source {ROOT}/env to point the service suites at these servers"
            ));
            Ok(())
        }
        "down" => {
            for name in ["postgres", "mysql", "mongodb-rs", "mongodb-standalone"] {
                stop(&root.join(name));
            }
            Ok(())
        }
        "env" => {
            say(&fs::read_to_string(root.join("env"))?);
            Ok(())
        }
        other => Err(format!("services {other}: expected up, down or env").into()),
    }
}
