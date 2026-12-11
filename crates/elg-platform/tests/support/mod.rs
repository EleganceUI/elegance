//! A private session bus for the tests that talk to D-Bus: a daemon of its own with nothing on it
//! that can be started on request, so that no real portal or notification server is reached, and
//! none is needed.
#![allow(dead_code)]

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

pub struct PrivateBus {
    child: Child,
    dir: PathBuf,
    pub address: String,
}

impl PrivateBus {
    /// Starts the daemon, or says why it cannot: where there is none the test is skipped, and fails
    /// when `ELG_DESKTOP_REQUIRED` is set.
    pub fn start(name: &str) -> Option<Self> {
        match Self::try_start(name) {
            Ok(bus) => Some(bus),
            Err(why) => {
                if std::env::var_os("ELG_DESKTOP_REQUIRED").is_some() {
                    panic!("ELG_DESKTOP_REQUIRED is set, and there is no private bus: {why}");
                }

                println!("{name}: no private bus ({why}), skipping");

                None
            }
        }
    }

    fn try_start(name: &str) -> Result<Self, String> {
        let dir = std::env::temp_dir().join(format!("elg-bus-{name}-{}", std::process::id()));

        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;

        let config = dir.join("bus.conf");
        let socket = dir.join("bus");

        // A session bus with nothing that can be started by it, and no policy to refuse.
        std::fs::write(
            &config,
            format!(
                "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
                 \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\n\
                 <busconfig><type>session</type><listen>unix:path={}</listen><auth>EXTERNAL</auth>\
                 <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
                 <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
                socket.display()
            ),
        )
        .map_err(|error| error.to_string())?;

        let mut child = Command::new("dbus-daemon")
            .arg("--nofork")
            .arg("--print-address=1")
            .arg("--config-file")
            .arg(&config)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| format!("dbus-daemon: {error}"))?;
        let mut address = String::new();

        BufReader::new(child.stdout.take().expect("the daemon's output"))
            .read_line(&mut address)
            .map_err(|error| error.to_string())?;

        let address = address.trim().to_owned();

        if address.is_empty() {
            let _ = child.kill();

            return Err("the daemon did not say where it listens".to_owned());
        }

        Ok(Self {
            child,
            dir,
            address,
        })
    }

    /// Makes this the session bus of the process. Call it before any thread is started: nothing may
    /// be reading the environment while it is set.
    pub fn use_it(&self) {
        // SAFETY: the caller has not started a thread, as the tests are programs with a `main` of
        // their own.
        unsafe { std::env::set_var("DBUS_SESSION_BUS_ADDRESS", &self.address) };
    }
}

impl Drop for PrivateBus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
