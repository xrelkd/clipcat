use clipcat_proto as proto;
use tonic::{Request, Response, Status};

use crate::watcher::ClipboardWatcher;

pub struct WatcherService {
    watcher: ClipboardWatcher,
}

impl WatcherService {
    #[inline]
    pub const fn new(watcher: ClipboardWatcher) -> Self { Self { watcher } }
}

#[tonic::async_trait]
impl proto::Watcher for WatcherService {
    async fn enable_watcher(
        &self,
        _request: Request<()>,
    ) -> Result<Response<proto::WatcherStateReply>, Status> {
        self.watcher.enable();
        let state = proto::WatcherStateReply { state: self.watcher.state().into() };
        Ok(Response::new(state))
    }

    async fn disable_watcher(
        &self,
        _request: Request<()>,
    ) -> Result<Response<proto::WatcherStateReply>, Status> {
        self.watcher.disable();
        let state = proto::WatcherStateReply { state: self.watcher.state().into() };
        Ok(Response::new(state))
    }

    async fn toggle_watcher(
        &self,
        _request: Request<()>,
    ) -> Result<Response<proto::WatcherStateReply>, Status> {
        self.watcher.toggle();
        let state = proto::WatcherStateReply { state: self.watcher.state().into() };
        Ok(Response::new(state))
    }

    async fn get_watcher_state(
        &self,
        _request: Request<()>,
    ) -> Result<Response<proto::WatcherStateReply>, Status> {
        let state = proto::WatcherStateReply { state: self.watcher.state().into() };
        Ok(Response::new(state))
    }
}
