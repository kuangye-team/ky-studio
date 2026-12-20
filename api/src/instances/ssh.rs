use super::{Engine, Profile, Ssh};
use crate::error::{Error, Result};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::{
    io::AsyncWriteExt,
    process::{Child, Command},
};
pub struct Bridge {
    pub client: reqwest::Client,
    child: Child,
    _temp: tempfile::TempDir,
}
impl Bridge {
    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}
pub(super) fn credentials(settings: &Ssh) -> Result<Option<String>> {
    let password = settings.password.as_deref().unwrap_or("");
    match settings.auth.as_str() {
        "key" => settings
            .private_key
            .as_ref()
            .map(|key| serde_json::to_string(&(key, password)).map_err(Error::from))
            .transpose(),
        "password" if !password.is_empty() => Ok(Some(password.into())),
        _ => Ok(None),
    }
}

pub(super) fn command(
    settings: &Ssh,
    secret: Option<&str>,
    data: &Path,
    tmp: &Path,
) -> Result<Command> {
    let secret = secret
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::invalid("Enter your password or choose a private key."))?;
    let mut cmd = Command::new("ssh");
    cmd.kill_on_drop(true)
        .args([
            "-o",
            "ConnectTimeout=6",
            "-o",
            "StrictHostKeyChecking=accept-new",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "ServerAliveInterval=15",
            "-o",
            "ServerAliveCountMax=2",
        ])
        .arg("-o")
        .arg(format!(
            "UserKnownHostsFile=\"{}\" ~/.ssh/known_hosts",
            std::path::absolute(data.join("ssh_known_hosts"))?.display()
        ))
        .arg("-p")
        .arg(settings.port.to_string())
        .arg("-l")
        .arg(&settings.username);
    let key: (String, String);
    let secret = if settings.auth == "key" {
        key = serde_json::from_str(secret)?;
        let path = tmp.join("identity");
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        std::io::Write::write_all(
            &mut opts.open(&path)?,
            format!("{}\n", key.0.trim().replace('\r', "")).as_bytes(),
        )?;
        cmd.arg("-i").arg(path).args([
            "-o",
            "IdentitiesOnly=yes",
            "-o",
            "IdentityAgent=none",
            "-o",
            "PreferredAuthentications=publickey",
        ]);
        (!key.1.is_empty()).then_some(key.1.as_str())
    } else {
        cmd.args(["-o", "PubkeyAuthentication=no"]);
        Some(secret)
    };
    if let Some(secret) = secret {
        #[cfg(unix)]
        let helper = {
            use std::os::unix::fs::PermissionsExt;
            let p = tmp.join("askpass");
            std::fs::write(&p, "#!/bin/sh\nprintf '%s\\n' \"$STUDIO_SSH_SECRET\"\n")?;
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700))?;
            p
        };
        #[cfg(windows)]
        let helper = {
            let p = tmp.join("askpass.cmd");
            std::fs::write(
                &p,
                "@powershell -NoProfile -Command \"[Console]::WriteLine($env:STUDIO_SSH_SECRET)\"\r\n",
            )?;
            p
        };
        cmd.env("SSH_ASKPASS", helper)
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("DISPLAY", "studio")
            .env("STUDIO_SSH_SECRET", secret)
            .args(["-o", "NumberOfPasswordPrompts=1"]);
    } else {
        cmd.args(["-o", "BatchMode=yes"]);
    }
    Ok(cmd)
}
pub async fn connect(
    settings: &Ssh,
    secret: Option<&str>,
    data: &Path,
    target: &url::Url,
) -> Result<Bridge> {
    let tmp = tempfile::tempdir()?;
    let mut cmd = command(settings, secret, data, tmp.path())?;
    #[cfg(unix)]
    let (client, socket) = {
        let path = tmp.path().join("forward");
        // Helpers can open a session on this instance's authenticated tunnel.
        cmd.args(["-M", "-S"]).arg(tmp.path().join("control"));
        cmd.arg("-L").arg(format!(
            "{}:{}:{}",
            path.display(),
            target.host_str().unwrap(),
            target.port_or_known_default().unwrap()
        ));
        (
            super::engine::client().unix_socket(path.clone()).build()?,
            path,
        )
    };
    #[cfg(not(unix))]
    let (client, socket) = {
        // SOCKS routes each request to its own destination.
        let _ = target;
        let reserve = std::net::TcpListener::bind(("127.0.0.1", 0))?;
        let address = reserve.local_addr()?;
        drop(reserve);
        cmd.arg("-D").arg(address.to_string());
        (
            super::engine::client()
                .proxy(reqwest::Proxy::all(format!("socks5h://{address}"))?)
                .build()?,
            address,
        )
    };
    let mut child = cmd
        .arg("-N")
        .arg("--")
        .arg(&settings.host)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    for _ in 0..180 {
        if child.try_wait()?.is_some() {
            return Err(Error::unavailable(
                "SSH connection failed. Check the host identity, username, and sign-in settings.",
            ));
        }
        #[cfg(unix)]
        let ready = socket.exists();
        #[cfg(not(unix))]
        let ready = tokio::net::TcpStream::connect(socket).await.is_ok();
        if ready {
            // OpenSSH has authenticated and bound its forwarding endpoint.
            let _ = std::fs::remove_file(tmp.path().join("identity"));
            return Ok(Bridge {
                client,
                child,
                _temp: tmp,
            });
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Err(Error::unavailable(
        "The SSH connection timed out. Check the instance address.",
    ))
}
// SSH commands run without the interactive shell's environment activation.
// Pass paths as separate arguments, including paths containing shell metacharacters.
pub(super) fn python(profile: &Profile, args: &[&str]) -> Vec<String> {
    let settings = profile.setup.as_ref();
    let explicit = settings.map_or("", |s| s.python.as_str());
    let script = r#"
root=$1
python=$2
venv=$3
shift 3
if [ -n "$root" ] && [ "$venv" = yes ] && [ -x "$root/.venv/bin/python" ]; then
    exec "$root/.venv/bin/python" "$@"
fi
if [ -n "$python" ]; then exec "$python" "$@"; fi
if [ -n "$root" ]; then
    for python in "$root/.venv/bin/python" "$root/venv/bin/python"; do
        if [ -x "$python" ]; then exec "$python" "$@"; fi
    done
fi
# Noninteractive SSH may expose a bare system Python ahead of ComfyUI's Conda
# environment. Check module availability without importing torch or reading stdin.
usable_python() {
    "$1" -I -c 'from importlib.util import find_spec
raise SystemExit(not (find_spec("pip") and find_spec("torch")))' </dev/null >/dev/null 2>&1
}
# Conda records named environments even when SSH does not activate them.
# Use a separate descriptor so the selected interpreter inherits the request on stdin.
registry="$HOME/.conda/environments.txt"
conda_python=
if [ -f "$registry" ] && [ -r "$registry" ]; then
    processes=
    if [ -d "$root" ]; then
        for process in /proc/[0-9]*; do
            if [ "$process/cwd" -ef "$root" ]; then processes="$processes $process"; fi
        done
    fi
    while IFS= read -r prefix <&3 || [ -n "$prefix" ]; do
        case "$prefix" in /*) ;; *) continue ;; esac
        candidate="$prefix/bin/python"
        [ -x "$candidate" ] || continue
        # Prefer a registered interpreter already running from this installation.
        for process in $processes; do
            if [ "$process/exe" -ef "$candidate" ] && usable_python "$candidate"; then
                exec "$candidate" "$@" 3<&-
            fi
        done
        if [ -z "$conda_python" ] && usable_python "$candidate"; then
            conda_python=$candidate
        fi
    done 3< "$registry"
fi
fallback=
for python in "$(command -v python3)" "$HOME/miniconda3/bin/python" "$HOME/anaconda3/bin/python" /opt/conda/bin/python "$(command -v python)"; do
    [ -x "$python" ] || continue
    if [ -z "$fallback" ]; then fallback=$python; fi
    if usable_python "$python"; then exec "$python" "$@"; fi
done
if [ -n "$conda_python" ]; then exec "$conda_python" "$@"; fi
# A fresh installation may not have either package yet.
exec "${fallback:-python}" "$@"
"#;
    let venv = if settings.is_some_and(|s| s.venv) {
        "yes"
    } else {
        "no"
    };
    [
        "sh",
        "-c",
        script,
        "studio",
        &profile.directory,
        explicit,
        venv,
    ]
    .into_iter()
    .chain(args.iter().copied())
    .map(String::from)
    .collect()
}

pub async fn helper(
    e: &Engine,
    args: &[String],
    input: Vec<u8>,
    timeout_seconds: u64,
) -> Result<std::process::Output> {
    let settings = e.profile.ssh.as_ref().unwrap();
    let tmp = tempfile::tempdir()?;
    let cmdline = shlex::try_join(args.iter().map(String::as_str))
        .map_err(|_| Error::invalid("The instance settings contain invalid characters."))?;
    let mut cmd = command(settings, e.secret.as_deref(), &e.data, tmp.path())?;
    #[cfg(unix)]
    if let Some(bridge) = e.transport.bridge.lock().await.as_ref() {
        cmd.arg("-S").arg(bridge._temp.path().join("control"));
    }
    let mut child = cmd
        .arg("--")
        .arg(&settings.host)
        .arg(cmdline)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let out = tokio::time::timeout(Duration::from_secs(timeout_seconds), async {
        child.stdin.take().unwrap().write_all(&input).await?;
        child.wait_with_output().await
    })
    .await
    .map_err(|_| Error::unavailable("The instance action timed out."))??;
    Ok(out)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn ssh_requires_credentials_and_disables_system_keys_for_passwords() {
        let tmp = tempfile::tempdir().unwrap();
        let settings: Ssh = serde_json::from_value(serde_json::json!({
            "host": "example.invalid", "username": "test", "auth": "password"
        }))
        .unwrap();
        let build = |secret| command(&settings, secret, tmp.path(), tmp.path());
        assert!(build(None).is_err());
        assert!(build(Some("")).is_err());
        let cmd = build(Some("test password")).unwrap();
        assert!(
            cmd.as_std()
                .get_args()
                .any(|a| a == "PubkeyAuthentication=no")
        );
    }

    #[test]
    fn ssh_accepts_an_uploaded_key_without_a_passphrase() {
        let tmp = tempfile::tempdir().unwrap();
        let settings: Ssh = serde_json::from_value(serde_json::json!({
            "host": "example.invalid", "username": "test", "auth": "key", "private_key": "test key"
        }))
        .unwrap();
        let secret = credentials(&settings).unwrap();
        let cmd = command(&settings, secret.as_deref(), tmp.path(), tmp.path()).unwrap();
        for arg in ["IdentitiesOnly=yes", "IdentityAgent=none", "BatchMode=yes"] {
            assert!(cmd.as_std().get_args().any(|a| a == arg));
        }
    }

    #[test]
    fn ssh_python_finds_registered_conda_env_and_preserves_input() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path();
        let profile: Profile = serde_json::from_value(serde_json::json!({
            "kind": "remote", "name": "test", "url": "http://localhost:8180",
            "directory": home.join("ComfyUI"), "setup": {"venv": false}
        }))
        .unwrap();
        let executable = |path: &Path, body: &str| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, format!("#!/bin/sh\n{body}")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).unwrap();
        };
        executable(&home.join("python3"), "exit 1");
        executable(&home.join("conda/bin/python"), "exit 1");
        let env = home.join("conda/envs/custom name");
        executable(
            &env.join("bin/python"),
            r#"if [ "$1" = "-I" ]; then exit 0; fi
read -r line
printf '%s:%s:%s' "$0" "$1" "$line""#,
        );
        std::fs::create_dir(home.join(".conda")).unwrap();
        std::fs::write(
            home.join(".conda/environments.txt"),
            format!("{0}/missing\n{0}/conda\n{1}", home.display(), env.display()),
        )
        .unwrap();
        let args = python(&profile, &["run"]);
        let mut child = std::process::Command::new("/bin/sh")
            .args(&args[1..])
            .env("HOME", home)
            .env("PATH", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"request\n").unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert_eq!(
            out.stdout,
            format!("{}/bin/python:run:request", env.display()).as_bytes()
        );
    }

    #[test]
    fn ssh_python_handles_noninteractive_conda_and_instance_overrides() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Comfy UI 'test'");
        let mut profile: Profile = serde_json::from_value(serde_json::json!({
            "kind": "remote", "name": "test", "url": "http://localhost:8180",
            "directory": root, "setup": {}
        }))
        .unwrap();
        let check = |profile: &Profile, expected: &Path| {
            std::fs::create_dir_all(expected.parent().unwrap()).unwrap();
            std::fs::write(expected, "#!/bin/sh\nprintf '%s' \"$0\"").unwrap();
            std::fs::set_permissions(expected, std::fs::Permissions::from_mode(0o700)).unwrap();
            let args = python(profile, &["-I", "-c", "pass"]);
            let output = std::process::Command::new("/bin/sh")
                .args(&args[1..])
                .env("HOME", tmp.path())
                .env("PATH", tmp.path())
                .output()
                .unwrap();
            assert!(output.status.success());
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                expected.to_string_lossy()
            );
        };
        check(&profile, &tmp.path().join("miniconda3/bin/python"));
        let system = tmp.path().join("python3");
        std::fs::write(&system, "#!/bin/sh\nexit 1").unwrap();
        std::fs::set_permissions(&system, std::fs::Permissions::from_mode(0o700)).unwrap();
        check(&profile, &tmp.path().join("miniconda3/bin/python"));
        check(&profile, &system);
        check(&profile, &root.join("venv/bin/python"));
        let explicit = tmp.path().join("custom python");
        profile.setup.as_mut().unwrap().python = explicit.to_string_lossy().into();
        check(&profile, &explicit);
        profile.setup.as_mut().unwrap().venv = true;
        check(&profile, &root.join(".venv/bin/python"));
    }
}
