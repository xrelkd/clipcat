use super::{Error, SingleInstance};

#[test]
fn acquire_creates_lock_file() {
    let runtime_dir = tempfile::tempdir().expect("tempdir");
    let guard = SingleInstance::try_acquire_in("tray", runtime_dir.path());
    assert!(guard.is_ok());

    let lock_path = runtime_dir.path().join("clipcat").join("clipcat-gui").join("tray.lock");
    assert!(lock_path.is_file());

    drop(guard);
}

#[test]
fn second_acquire_same_name_fails() {
    let runtime_dir = tempfile::tempdir().expect("tempdir");
    let _guard = SingleInstance::try_acquire_in("manager", runtime_dir.path())
        .unwrap_or_else(|err| panic!("first acquire should succeed: {err}"));

    let err = match SingleInstance::try_acquire_in("manager", runtime_dir.path()) {
        Ok(_guard) => panic!("second acquire should fail"),
        Err(err) => err,
    };
    assert!(matches!(err, Error::AlreadyRunning { name } if name == "manager"));
}

#[test]
fn different_names_can_acquire() {
    let runtime_dir = tempfile::tempdir().expect("tempdir");
    let _tray = SingleInstance::try_acquire_in("tray", runtime_dir.path())
        .unwrap_or_else(|err| panic!("tray acquire should succeed: {err}"));
    let _manager = SingleInstance::try_acquire_in("manager", runtime_dir.path())
        .unwrap_or_else(|err| panic!("manager acquire should succeed: {err}"));
}

#[test]
fn lock_released_after_drop() {
    let runtime_dir = tempfile::tempdir().expect("tempdir");
    let guard = SingleInstance::try_acquire_in("tray", runtime_dir.path())
        .unwrap_or_else(|err| panic!("first acquire should succeed: {err}"));
    drop(guard);

    let guard2 = SingleInstance::try_acquire_in("tray", runtime_dir.path());
    assert!(guard2.is_ok());

    drop(guard2);
}
