use super::*;

const PF: &str = r"C:\Program Files";

fn config(command: &str) -> ServiceConfig {
    ServiceConfig {
        command: command.to_owned(),
        display_name: "old name".to_owned(),
        account: "LocalSystem".to_owned(),
        own_process: true,
        running: true,
    }
}

#[test]
fn only_a_service_we_would_have_registered_is_ours() {
    let pf = Path::new(PF);
    let of = |c: &ServiceConfig| classify(Some(c), pf);
    assert_eq!(classify(None, pf), Existing::Absent);
    let hand = config(r#""C:\Program Files\SideDeck Sensors\sidedeck-sensors.exe" service"#);
    assert_eq!(
        of(&hand),
        Existing::Ours(r"C:\Program Files\SideDeck Sensors\sidedeck-sensors.exe".into())
    );
    for command in [
        r"C:\Program Files\SideDeck\sidedeck-sensors.exe service",
        r#""C:\Program Files\SideDeck\sidedeck-sensors.exe""#,
        r#""C:\Program Files\SideDeck\sidedeck-sensors.exe" service --x"#,
        r#""C:\Program Files\SideDeck\other.exe" service"#,
        r#""C:\Users\a\sidedeck-sensors.exe" service"#,
        r#""C:\Program Files\..\Users\sidedeck-sensors.exe" service"#,
        r#""C:\a.exe" "C:\Program Files\x\sidedeck-sensors.exe" service"#,
    ] {
        assert_eq!(of(&config(command)), Existing::Foreign, "{command}");
    }
    let mut other_account = hand.clone();
    other_account.account = r".\someone".to_owned();
    assert_eq!(of(&other_account), Existing::Foreign);
    let mut shared = hand;
    shared.own_process = false;
    assert_eq!(of(&shared), Existing::Foreign);
}

#[derive(Default)]
struct Fake {
    service: Option<ServiceConfig>,
    log: Vec<String>,
    fail_stop: bool,
    fail_register: bool,
    /// Number of `start` calls that fail.
    failing_starts: u32,
}

impl Scm for Fake {
    fn query(&mut self) -> Result<Option<ServiceConfig>, String> {
        Ok(self.service.clone())
    }
    fn stop(&mut self) -> Result<(), String> {
        self.log.push("stop".into());
        if self.fail_stop {
            return Err("did not stop".into());
        }
        if let Some(s) = &mut self.service {
            s.running = false;
        }
        Ok(())
    }
    fn register(&mut self, command: &str, display_name: &str) -> Result<(), String> {
        self.log.push("register".into());
        if std::mem::take(&mut self.fail_register) {
            return Err("refused".into());
        }
        let running = self.service.as_ref().is_some_and(|s| s.running);
        self.service = Some(ServiceConfig {
            display_name: display_name.to_owned(),
            running,
            ..config(command)
        });
        Ok(())
    }
    fn start(&mut self) -> Result<(), String> {
        self.log.push("start".into());
        if self.failing_starts > 0 {
            self.failing_starts -= 1;
            return Err("did not start".into());
        }
        self.service.as_mut().ok_or("no service")?.running = true;
        Ok(())
    }
    fn delete(&mut self) -> Result<(), String> {
        self.log.push("delete".into());
        self.service = None;
        Ok(())
    }
}

/// A stand-in for Program Files in the temporary folder.
struct Sandbox(PathBuf);

impl Sandbox {
    fn new(name: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("sidedeck-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("SideDeck")).unwrap();
        std::fs::write(root.join("staged.exe"), "new").unwrap();
        Self(root)
    }
    fn folder(&self) -> PathBuf {
        self.0.join("SideDeck")
    }
    fn put(&self, path: &str, content: &str) -> PathBuf {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, content).unwrap();
        path
    }
    fn read(&self, path: &str) -> Option<String> {
        std::fs::read_to_string(self.0.join(path)).ok()
    }
    fn install(&self, scm: &mut Fake) -> Result<(), Failure> {
        install_service(scm, &self.0.join("staged.exe"), &self.folder(), &self.0)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_fresh_install_copies_registers_and_starts() {
    let sandbox = Sandbox::new("fresh");
    let mut scm = Fake::default();
    sandbox.install(&mut scm).unwrap();
    assert_eq!(scm.log, ["register", "start"]);
    assert_eq!(
        sandbox.read(r"SideDeck\sidedeck-sensors.exe").unwrap(),
        "new"
    );
    let service = scm.service.unwrap();
    assert_eq!(
        service.command,
        command_line(&sandbox.folder().join(EXE_NAME))
    );
    assert!(service.running);
}

#[test]
fn an_upgrade_stops_first_and_leaves_no_backup() {
    let sandbox = Sandbox::new("upgrade");
    let exe = sandbox.put(r"SideDeck\sidedeck-sensors.exe", "old");
    let mut scm = Fake {
        service: Some(config(&command_line(&exe))),
        ..Fake::default()
    };
    sandbox.install(&mut scm).unwrap();
    assert_eq!(scm.log, ["stop", "register", "start"]);
    assert_eq!(
        sandbox.read(r"SideDeck\sidedeck-sensors.exe").unwrap(),
        "new"
    );
    assert_eq!(sandbox.read(r"SideDeck\sidedeck-sensors.old"), None);
}

#[test]
fn a_hand_made_install_is_taken_over_and_only_known_files_go() {
    let sandbox = Sandbox::new("takeover");
    let exe = sandbox.put(r"SideDeck Sensors\sidedeck-sensors.exe", "hand");
    sandbox.put(r"SideDeck Sensors\sidedeck-sensors.old", "older");
    sandbox.put(r"SideDeck Sensors\notes.txt", "mine");
    let mut scm = Fake {
        service: Some(config(&command_line(&exe))),
        ..Fake::default()
    };
    sandbox.install(&mut scm).unwrap();
    assert_eq!(
        scm.service.unwrap().command,
        command_line(&sandbox.folder().join(EXE_NAME))
    );
    assert_eq!(sandbox.read(r"SideDeck Sensors\sidedeck-sensors.exe"), None);
    assert_eq!(sandbox.read(r"SideDeck Sensors\sidedeck-sensors.old"), None);
    assert_eq!(sandbox.read(r"SideDeck Sensors\notes.txt").unwrap(), "mine");
}

#[test]
fn a_service_that_will_not_start_is_rolled_back() {
    let sandbox = Sandbox::new("rollback");
    let exe = sandbox.put(r"SideDeck Sensors\sidedeck-sensors.exe", "hand");
    sandbox.put(r"SideDeck\sidedeck-sensors.exe", "old");
    let previous = config(&command_line(&exe));
    let mut scm = Fake {
        service: Some(previous.clone()),
        failing_starts: 1,
        ..Fake::default()
    };
    let error = sandbox.install(&mut scm).unwrap_err();
    assert!(error.to_string().contains("restored"), "{error}");
    assert_eq!(scm.service, Some(previous));
    assert_eq!(
        sandbox.read(r"SideDeck\sidedeck-sensors.exe").unwrap(),
        "old"
    );
    assert_eq!(
        sandbox
            .read(r"SideDeck Sensors\sidedeck-sensors.exe")
            .unwrap(),
        "hand"
    );
}

#[test]
fn a_failed_first_install_leaves_no_service() {
    let sandbox = Sandbox::new("nothing");
    let mut scm = Fake {
        fail_register: true,
        ..Fake::default()
    };
    sandbox.install(&mut scm).unwrap_err();
    assert_eq!(scm.service, None);
    assert_eq!(sandbox.read(r"SideDeck\sidedeck-sensors.exe"), None);
}

#[test]
fn nothing_changes_if_the_old_service_does_not_stop_or_is_not_ours() {
    let sandbox = Sandbox::new("untouched");
    let exe = sandbox.put(r"SideDeck\sidedeck-sensors.exe", "old");
    let mut scm = Fake {
        service: Some(config(&command_line(&exe))),
        fail_stop: true,
        ..Fake::default()
    };
    sandbox.install(&mut scm).unwrap_err();
    assert_eq!(scm.log, ["stop"]);
    let mut foreign = Fake {
        service: Some(config(r#""C:\other.exe""#)),
        ..Fake::default()
    };
    assert_eq!(sandbox.install(&mut foreign), Err(Failure::Foreign));
    assert_eq!(
        remove_service(&mut foreign, &sandbox.0),
        Err(Failure::Foreign)
    );
    assert!(foreign.log.is_empty());
    assert_eq!(
        sandbox.read(r"SideDeck\sidedeck-sensors.exe").unwrap(),
        "old"
    );
}

#[test]
fn removal_stops_then_deletes_and_tolerates_absence() {
    let pf = Path::new(PF);
    let mut scm = Fake::default();
    remove_service(&mut scm, pf).unwrap();
    assert!(scm.log.is_empty());
    scm.service = Some(config(
        r#""C:\Program Files\SideDeck\sidedeck-sensors.exe" service"#,
    ));
    remove_service(&mut scm, pf).unwrap();
    assert_eq!(scm.log, ["stop", "delete"]);
}

#[test]
fn pawnio_runs_only_when_useful() {
    use Installed::*;
    assert_eq!(
        pawnio_plan(false, Missing, true),
        PawnIoPlan::UnsupportedCpu
    );
    assert_eq!(
        pawnio_plan(true, Current, true),
        PawnIoPlan::AlreadyInstalled
    );
    assert_eq!(pawnio_plan(true, Missing, false), PawnIoPlan::NotBundled);
    assert_eq!(pawnio_plan(true, Missing, true), PawnIoPlan::Run);
    assert_eq!(pawnio_plan(true, Outdated, true), PawnIoPlan::Run);
}
