use crate::notification::traits;

#[derive(Clone, Copy, Debug, Default)]
pub struct Notification;

impl traits::NotificationBackend for Notification {}

pub struct Worker;
