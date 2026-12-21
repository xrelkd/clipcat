mod error;

use std::path::PathBuf;

use snafu::ResultExt;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{UnixListener, UnixStream},
    sync::mpsc,
};

pub use self::error::Error;
use self::error::{
    BindSocketSnafu, ConnectSocketSnafu, CreateSocketDirectorySnafu, ReadResponseSnafu,
    SendCommandSnafu,
};
use crate::cli::ManagerPage;

const PROTOCOL_VERSION: u8 = 1;
const CMD_SHOW: u8 = 1;
const STATUS_OK: u8 = 0;
const STATUS_ERR: u8 = 1;

const PAGE_CLIPS: u8 = 0;
const PAGE_STATUS: u8 = 1;
const PAGE_ABOUT: u8 = 2;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ControlCommand {
    Show { page: ManagerPage },
}

pub fn socket_path() -> PathBuf {
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("TMPDIR").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    runtime_dir.join("clipcat-gui").join("manager.sock")
}

pub async fn send_show_page(page: ManagerPage) -> Result<(), Error> {
    let path = socket_path();
    let mut stream = UnixStream::connect(&path)
        .await
        .with_context(|_| ConnectSocketSnafu { path: path.clone() })?;

    let request = [PROTOCOL_VERSION, CMD_SHOW, encode_page(page)];
    stream.write_all(&request).await.context(SendCommandSnafu)?;
    stream.shutdown().await.context(SendCommandSnafu)?;

    let mut response = [0_u8; 1];
    let _bytes = stream.read_exact(&mut response).await.context(ReadResponseSnafu)?;
    if response[0] == STATUS_OK {
        return Ok(());
    }

    Err(Error::Rejected { message: format!("status={}", response[0]) })
}

pub fn spawn_listener(tx: mpsc::UnboundedSender<ControlCommand>) -> Result<(), Error> {
    let path = socket_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|_| CreateSocketDirectorySnafu { path: parent.to_path_buf() })?;
    }

    if path.exists() {
        drop(std::fs::remove_file(&path));
    }

    let listener =
        UnixListener::bind(&path).with_context(|_| BindSocketSnafu { path: path.clone() })?;

    drop(tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                continue;
            };
            let tx = tx.clone();
            drop(tokio::spawn(async move {
                handle_connection(stream, tx).await;
            }));
        }
    }));

    Ok(())
}

async fn handle_connection(mut stream: UnixStream, tx: mpsc::UnboundedSender<ControlCommand>) {
    let mut request = [0_u8; 3];
    if stream.read_exact(&mut request).await.is_err() {
        return;
    }

    let response = decode_command(request).map_or([STATUS_ERR], |command| {
        let _send = tx.send(command);
        [STATUS_OK]
    });

    drop(stream.write_all(&response).await);
    drop(stream.shutdown().await);
}

fn decode_command(request: [u8; 3]) -> Option<ControlCommand> {
    let [version, command, payload] = request;
    if version != PROTOCOL_VERSION {
        return None;
    }

    match command {
        CMD_SHOW => Some(ControlCommand::Show { page: decode_page(payload)? }),
        _ => None,
    }
}

const fn encode_page(page: ManagerPage) -> u8 {
    match page {
        ManagerPage::Clips => PAGE_CLIPS,
        ManagerPage::Status => PAGE_STATUS,
        ManagerPage::About => PAGE_ABOUT,
    }
}

const fn decode_page(value: u8) -> Option<ManagerPage> {
    match value {
        PAGE_CLIPS => Some(ManagerPage::Clips),
        PAGE_STATUS => Some(ManagerPage::Status),
        PAGE_ABOUT => Some(ManagerPage::About),
        _ => None,
    }
}

pub fn cleanup_socket() {
    let path = socket_path();
    if path.exists() {
        drop(std::fs::remove_file(path));
    }
}
