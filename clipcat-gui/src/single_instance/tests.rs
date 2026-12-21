use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use super::{Error, SingleInstance};

fn temp_runtime_dir(label: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_nanos();
    std::env::temp_dir().join(format!("clipcat-gui-test-{label}-{}-{nanos}", std::process::id()))
}

#[test]
fn acquire_creates_lock_file() {
    let runtime_dir = temp_runtime_dir("acquire");
    let guard = SingleInstance::try_acquire_in("tray", &runtime_dir);
    assert!(guard.is_ok());

    let lock_path = runtime_dir.join("clipcat-gui").join("tray.lock");
    assert!(lock_path.is_file());

    drop(guard);
    drop(fs::remove_dir_all(runtime_dir));
}

#[test]
fn second_acquire_same_name_fails() {
    let runtime_dir = temp_runtime_dir("same");
    let _guard = SingleInstance::try_acquire_in("manager", &runtime_dir)
        .unwrap_or_else(|err| panic!("first acquire should succeed: {err}"));

    let err = match SingleInstance::try_acquire_in("manager", &runtime_dir) {
        Ok(_guard) => panic!("second acquire should fail"),
        Err(err) => err,
    };
    assert!(matches!(err, Error::AlreadyRunning { name } if name == "manager"));

    drop(fs::remove_dir_all(runtime_dir));
}

#[test]
fn different_names_can_acquire() {
    let runtime_dir = temp_runtime_dir("different");
    let _tray = SingleInstance::try_acquire_in("tray", &runtime_dir)
        .unwrap_or_else(|err| panic!("tray acquire should succeed: {err}"));
    let _manager = SingleInstance::try_acquire_in("manager", &runtime_dir)
        .unwrap_or_else(|err| panic!("manager acquire should succeed: {err}"));

    drop(fs::remove_dir_all(runtime_dir));
}

#[test]
fn lock_released_after_drop() {
    let runtime_dir = temp_runtime_dir("drop");
    let guard = SingleInstance::try_acquire_in("tray", &runtime_dir)
        .unwrap_or_else(|err| panic!("first acquire should succeed: {err}"));
    drop(guard);

    let guard2 = SingleInstance::try_acquire_in("tray", &runtime_dir);
    assert!(guard2.is_ok());

    drop(guard2);
    drop(fs::remove_dir_all(runtime_dir));
}
