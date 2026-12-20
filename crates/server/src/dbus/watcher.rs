use clipcat_dbus_variant as dbus_variant;
use zbus::interface;

use crate::{metrics, watcher::ClipboardWatcher};

pub struct WatcherService {
    watcher: ClipboardWatcher,
}

impl WatcherService {
    #[inline]
    pub const fn new(watcher: ClipboardWatcher) -> Self { Self { watcher } }
}

#[interface(name = "org.clipcat.clipcat.Watcher")]
impl WatcherService {
    fn enable(&self) -> dbus_variant::WatcherState {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.watcher.enable();
        self.watcher.state().into()
    }

    fn disable(&self) -> dbus_variant::WatcherState {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.watcher.disable();
        self.watcher.state().into()
    }

    fn toggle(&self) -> dbus_variant::WatcherState {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.watcher.toggle();
        self.watcher.state().into()
    }

    fn get_state(&self) -> dbus_variant::WatcherState {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.watcher.state().into()
    }
}
