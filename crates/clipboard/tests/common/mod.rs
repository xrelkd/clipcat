use std::{
    ffi::{OsStr, OsString},
    sync::{Mutex, MutexGuard, OnceLock},
    time::Duration,
};

use clipcat_base::ClipboardContent;
use clipcat_clipboard::{
    ClipboardLoad, ClipboardLoadExt, ClipboardStore, ClipboardStoreExt, ClipboardSubscribe,
    ClipboardWait, Error,
};

static ENV_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

pub struct BackendGuard {
    _lock: MutexGuard<'static, ()>,
    previous: Option<OsString>,
}

impl BackendGuard {
    #[expect(unsafe_code, reason = "tests temporarily select a clipboard backend via process env")]
    pub fn set(backend: &str) -> Self {
        let lock = ENV_LOCK.get_or_init(|| Mutex::new(())).lock().expect("env lock poisoned");
        let key = "CLIPCAT_CLIPBOARD_BACKEND";
        let previous = std::env::var_os(key);
        unsafe {
            std::env::set_var(key, backend);
        }
        Self { _lock: lock, previous }
    }

    fn previous(&self) -> Option<&OsStr> { self.previous.as_deref() }
}

impl Drop for BackendGuard {
    #[expect(unsafe_code, reason = "tests restore the clipboard backend process env")]
    fn drop(&mut self) {
        let key = "CLIPCAT_CLIPBOARD_BACKEND";
        unsafe {
            match &self.previous {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

pub trait ClipboardTester {
    type Clipboard: 'static
        + Clone
        + Sync
        + Send
        + ClipboardSubscribe
        + ClipboardLoad
        + ClipboardStore;

    fn new_clipboard(&self) -> Result<Self::Clipboard, Error>;

    fn run(&self) -> Result<(), Error> {
        println!("Clear test");
        self.test_clean()?;

        println!("Store and load test");
        for i in 0..20 {
            let data_size = 1 << i;
            println!("Test with data size: {data_size}.");
            self.test_store_and_load(data_size)?;
            println!("Test with data size: {data_size}. Passed");
        }

        println!("Subscribe test");
        self.test_subscribe()?;
        Ok(())
    }

    fn test_store_and_load(&self, len: usize) -> Result<(), Error> {
        let clipboard = self.new_clipboard()?;

        let original_data: String = vec!['A'; len].into_iter().collect();
        clipboard.store(ClipboardContent::Plaintext(original_data.clone()))?;

        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(20));
            if let ClipboardContent::Plaintext(loaded_data) = clipboard.load(None)? {
                assert_eq!(loaded_data.len(), original_data.len());
                assert_eq!(loaded_data, original_data);
            } else {
                panic!("Content type is not matched");
            }
        }

        Ok(())
    }

    fn test_clean(&self) -> Result<(), Error> {
        let data = "This is a string";
        let clipboard = self.new_clipboard()?;

        clipboard.store(ClipboardContent::Plaintext(data.to_string()))?;
        assert_eq!(clipboard.load(None).unwrap(), ClipboardContent::Plaintext(data.to_string()));

        clipboard.clear()?;
        assert!(match clipboard.load(None) {
            Ok(ClipboardContent::Plaintext(s)) => s.is_empty(),
            Err(Error::Empty) => true,
            _ => false,
        });

        Ok(())
    }

    fn test_subscribe(&self) -> Result<(), Error> {
        let clipboard = self.new_clipboard()?;
        clipboard.clear()?;

        let observer1 = std::thread::spawn({
            let subscriber = clipboard.subscribe()?;
            let clipboard = clipboard.clone();
            move || -> Result<String, Error> {
                for _ in 0..20 {
                    let _unused = subscriber.wait();
                    match clipboard.load_string() {
                        Ok(data) => return Ok(data),
                        Err(Error::Empty) => {}
                        Err(err) => return Err(err),
                    }
                }
                Err(Error::Empty)
            }
        });

        let observer2 = std::thread::spawn({
            let subscriber = clipboard.subscribe()?;
            let clipboard = clipboard.clone();
            move || -> Result<String, Error> {
                for _ in 0..20 {
                    let _unused = subscriber.wait();
                    match clipboard.load_string() {
                        Ok(data) => return Ok(data),
                        Err(Error::Empty) => {}
                        Err(err) => return Err(err),
                    }
                }
                Err(Error::Empty)
            }
        });

        let observer3 = std::thread::spawn({
            let subscriber = clipboard.subscribe()?;
            move || -> Result<(), Error> {
                while subscriber.wait().is_ok() {}
                Ok(())
            }
        });

        std::thread::sleep(Duration::from_millis(10));
        let input = "test string for testing subscriber";
        clipboard.store_string(input)?;

        let output1 = observer1.join().unwrap()?;
        let output2 = observer2.join().unwrap()?;

        assert_eq!(input.len(), output1.len());
        assert_eq!(input, output1);

        assert_eq!(input, output2);
        assert_eq!(input.len(), output2.len());

        println!("Drop clipboard");
        drop(clipboard);
        observer3.join().unwrap()?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::BackendGuard;

    #[test]
    fn with_backend_sets_and_restores_env() {
        let key = "CLIPCAT_CLIPBOARD_BACKEND";
        let (original, value) = {
            let guard = BackendGuard::set("dummy-backend");
            let original = guard.previous().map(std::ffi::OsStr::to_os_string);
            let value = std::env::var(key).expect("env var should be set");
            drop(guard);
            (original, value)
        };

        let restored = {
            let guard = BackendGuard::set("__clipcat_test_probe__");
            guard.previous().map(std::ffi::OsStr::to_os_string)
        };

        assert_eq!(value, "dummy-backend");
        assert_eq!(restored, original);
    }
}
