use std::sync::{Arc, RwLock};

use clipcat_base::ClipboardContent;

use crate::{
    ClipboardKind, ClipboardLoad, ClipboardStore, ClipboardSubscribe, Error,
    pubsub::{self, Publisher, Subscriber},
};

#[derive(Clone, Debug)]
pub struct Clipboard {
    data: Arc<RwLock<Option<ClipboardContent>>>,
    publisher: Arc<Publisher>,
    subscriber: Subscriber,
}

impl Default for Clipboard {
    fn default() -> Self {
        let (publisher, subscriber) = pubsub::new(ClipboardKind::Clipboard);
        let data = Arc::default();
        Self { publisher: Arc::new(publisher), subscriber, data }
    }
}

impl Clipboard {
    #[inline]
    #[must_use]
    pub fn new() -> Self { Self::default() }

    #[inline]
    #[must_use]
    pub fn with_content(content: ClipboardContent) -> Self {
        let data = Arc::new(RwLock::new(Some(content)));
        let (publisher, subscriber) = pubsub::new(ClipboardKind::Clipboard);
        Self { data, publisher: Arc::new(publisher), subscriber }
    }
}

impl ClipboardSubscribe for Clipboard {
    type Subscriber = Subscriber;

    fn subscribe(&self) -> Result<Subscriber, Error> { Ok(self.subscriber.clone()) }
}

impl ClipboardLoad for Clipboard {
    fn load(&self, mime: Option<mime::Mime>) -> Result<ClipboardContent, Error> {
        let content = {
            let data_guard = self.data.read().map_err(|_| Error::Empty)?;
            data_guard.as_ref().ok_or(Error::Empty)?.clone()
        };
        match mime {
            Some(expected) if content.mime() == expected => Ok(content),
            Some(_) => Err(Error::Empty),
            None => Ok(content),
        }
    }
}

impl ClipboardStore for Clipboard {
    #[inline]
    fn store(&self, content: ClipboardContent) -> Result<(), Error> {
        let mime = content.mime();
        let mut data = self.data.write().map_err(|_| Error::PrimitivePoisoned)?;
        *data = Some(content);
        drop(data);
        self.publisher.notify_all(mime);
        Ok(())
    }

    fn clear(&self) -> Result<(), Error> {
        let mut data = self.data.write().map_err(|_| Error::PrimitivePoisoned)?;
        *data = None;
        drop(data);
        Ok(())
    }
}
