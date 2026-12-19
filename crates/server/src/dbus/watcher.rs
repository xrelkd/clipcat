use clipcat_dbus_variant as dbus_variant;
use zbus::interface;

use crate::{metrics, watcher::ClipboardWatcherToggle};

pub struct WatcherService {
    watcher_toggle: ClipboardWatcherToggle,
}

impl WatcherService {
    #[inline]
    pub const fn new(watcher_toggle: ClipboardWatcherToggle) -> Self { Self { watcher_toggle } }
}

#[interface(name = "org.clipcat.clipcat.Watcher")]
impl WatcherService {
    fn enable(&self) -> dbus_variant::WatcherState {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.watcher_toggle.enable();
        self.watcher_toggle.state().into()
    }

    fn disable(&self) -> dbus_variant::WatcherState {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.watcher_toggle.disable();
        self.watcher_toggle.state().into()
    }

    fn toggle(&self) -> dbus_variant::WatcherState {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.watcher_toggle.toggle();
        self.watcher_toggle.state().into()
    }

    fn get_state(&self) -> dbus_variant::WatcherState {
        metrics::dbus::REQUESTS_TOTAL.inc();
        let _histogram_timer = metrics::dbus::REQUEST_DURATION_SECONDS.start_timer();

        self.watcher_toggle.state().into()
    }
}
