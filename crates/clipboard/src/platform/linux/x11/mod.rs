mod error;

use std::{
    collections::HashMap,
    thread,
    time::{Duration, Instant},
};

use bytes::Bytes;
use clipcat_base::ClipboardContent;
use snafu::ResultExt;
use x11rb::{
    COPY_DEPTH_FROM_PARENT, CURRENT_TIME,
    connection::Connection,
    protocol::{
        Event,
        xproto::{
            self, Atom, AtomEnum, ConnectionExt, CreateWindowAux, EventMask, PropMode, Property,
            WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

pub use self::error::Error;
use crate::{ClipboardKind, uri_list};

const LONG_TIMEOUT: Duration = Duration::from_secs(2);
const SHORT_SLEEP: Duration = Duration::from_millis(5);

struct ClaimedSelection {
    conn: RustConnection,
    window: xproto::Window,
    selection: Atom,
    atoms: Atoms,
    data: HashMap<Atom, Vec<u8>>,
}

#[derive(Clone, Debug)]
struct Atoms {
    clipboard: Atom,
    primary: Atom,
    secondary: Atom,
    targets: Atom,
    utf8_string: Atom,
    text: Atom,
    text_plain_utf8: Atom,
    png: Atom,
    incr: Atom,
    property: Atom,
}

impl Atoms {
    fn intern(conn: &RustConnection) -> Result<Self, Error> {
        let clipboard = intern_atom(conn, b"CLIPBOARD")?;
        let primary = intern_atom(conn, b"PRIMARY")?;
        let secondary = intern_atom(conn, b"SECONDARY")?;
        let targets = intern_atom(conn, b"TARGETS")?;
        let utf8_string = intern_atom(conn, b"UTF8_STRING")?;
        let text = intern_atom(conn, b"TEXT")?;
        let text_plain_utf8 = intern_atom(conn, b"text/plain;charset=utf-8")?;
        let png = intern_atom(conn, b"image/png")?;
        let incr = intern_atom(conn, b"INCR")?;
        let property = intern_atom(conn, b"CLIPCAT_CLIPBOARD")?;
        Ok(Self {
            clipboard,
            primary,
            secondary,
            targets,
            utf8_string,
            text,
            text_plain_utf8,
            png,
            incr,
            property,
        })
    }

    const fn selection(&self, kind: ClipboardKind) -> Atom {
        match kind {
            ClipboardKind::Clipboard => self.clipboard,
            ClipboardKind::Primary => self.primary,
            ClipboardKind::Secondary => self.secondary,
        }
    }
}

/// Loads clipboard content from the X11 backend.
///
/// # Errors
///
/// Returns an [`Error`] when the X11 clipboard cannot be read or the requested
/// content type is unavailable or unsupported.
pub fn load(kind: ClipboardKind, mime: Option<mime::Mime>) -> Result<ClipboardContent, Error> {
    let (conn, _, window, atoms) = open(None)?;
    let requested = mime.unwrap_or(mime::TEXT_PLAIN_UTF_8);
    if requested.type_() == mime::TEXT {
        let mut targets = Vec::with_capacity(4);
        if uri_list::is_uri_list_mime(&requested)
            && let Ok(atom) = intern_atom(&conn, b"text/uri-list")
        {
            targets.push(atom);
        }
        targets.extend([atoms.utf8_string, atoms.text_plain_utf8, atoms.text]);

        for target in targets {
            match read_selection(&conn, window, &atoms, kind, target) {
                Ok(bytes) => {
                    let text = String::from_utf8(bytes).map_err(|_| Error::UnsupportedContent)?;
                    drop(conn.destroy_window(window));
                    drop(conn.flush());
                    return Ok(uri_list::resolve_text_content(&requested, &text));
                }
                Err(Error::ContentNotAvailable) => {}
                Err(err) => return Err(err),
            }
        }
        drop(conn.destroy_window(window));
        drop(conn.flush());
        return Err(Error::ContentNotAvailable);
    }

    if requested.type_() == mime::IMAGE {
        let bytes = read_selection(&conn, window, &atoms, kind, atoms.png)?;
        drop(conn.destroy_window(window));
        drop(conn.flush());
        return Ok(ClipboardContent::Image {
            width: 0,
            height: 0,
            bytes: Bytes::from(bytes),
            mime: mime::IMAGE_PNG,
        });
    }

    drop(conn.destroy_window(window));
    drop(conn.flush());
    Err(Error::UnsupportedContent)
}

/// Stores clipboard content in the X11 backend, invokes `on_ready` once
/// ownership is claimed, then blocks until selection ownership is lost or the
/// serve timeout expires.
///
/// # Errors
///
/// Returns an [`Error`] when the X11 connection cannot be established or
/// selection ownership cannot be claimed.
pub fn store_blocking_with_ready<F>(
    kind: ClipboardKind,
    content: ClipboardContent,
    on_ready: F,
) -> Result<(), Error>
where
    F: FnOnce(),
{
    let claimed = claim(kind, content)?;
    on_ready();
    serve_loop(claimed);
    Ok(())
}

/// Stores clipboard content in the X11 backend.
///
/// This function claims selection ownership and serves the stored content to
/// requestors from a background thread.
///
/// # Errors
///
/// Returns an [`Error`] when the X11 connection cannot be established or
/// selection ownership cannot be claimed.
pub fn store(kind: ClipboardKind, content: ClipboardContent) -> Result<(), Error> {
    let claimed = claim(kind, content)?;
    let handle =
        thread::Builder::new().name(format!("clipcat-x11-store-{kind:?}")).spawn(move || {
            serve_loop(claimed);
        });
    drop(handle);
    Ok(())
}

/// Clears the X11 clipboard selection.
///
/// # Errors
///
/// Returns an [`Error`] when the X11 connection or selection-clear request
/// fails.
pub fn clear(kind: ClipboardKind) -> Result<(), Error> {
    let (conn, _screen, window, atoms) = open(None)?;
    let selection = atoms.selection(kind);
    conn.set_selection_owner(x11rb::NONE, selection, CURRENT_TIME)
        .context(error::ConnectionSnafu)
        .map(|_| ())?;
    conn.flush().context(error::ConnectionSnafu)?;
    // Round-trip to ensure the server has applied the owner change before
    // returning.
    let _reply = conn
        .get_selection_owner(selection)
        .context(error::ConnectionSnafu)?
        .reply()
        .context(error::ReplySnafu)?;
    drop(conn.destroy_window(window));
    conn.flush().context(error::ConnectionSnafu)?;
    Ok(())
}

/// Lists available MIME/target type names currently offered by the X11
/// selection.
///
/// # Errors
///
/// Returns an [`Error`] when the X11 clipboard cannot be queried.
pub fn list_mime_types(kind: ClipboardKind) -> Result<Vec<String>, Error> {
    let (conn, _screen, window, atoms) = open(None)?;
    let selection = atoms.selection(kind);

    drop(
        conn.convert_selection(window, selection, atoms.targets, atoms.property, CURRENT_TIME)
            .context(error::ConnectionSnafu)?,
    );
    conn.flush().context(error::ConnectionSnafu)?;

    let deadline = Instant::now() + LONG_TIMEOUT;
    while Instant::now() < deadline {
        let Some(event) = conn.poll_for_event().context(error::ConnectionSnafu)? else {
            thread::sleep(SHORT_SLEEP);
            continue;
        };

        let Event::SelectionNotify(event) = event else {
            continue;
        };
        if event.requestor != window || event.selection != selection {
            continue;
        }
        if event.property == Atom::from(AtomEnum::NONE) {
            drop(conn.destroy_window(window));
            drop(conn.flush());
            return Ok(Vec::new());
        }

        let reply = conn
            .get_property(false, window, event.property, AtomEnum::NONE, 0, 1024 * 64)
            .context(error::ConnectionSnafu)?
            .reply()
            .context(error::ReplySnafu)?;

        let mut formats = Vec::new();
        if let Some(values) = reply.value32() {
            for atom in values {
                let name = conn
                    .get_atom_name(atom)
                    .context(error::ConnectionSnafu)?
                    .reply()
                    .context(error::ReplySnafu)?
                    .name;
                formats.push(String::from_utf8_lossy(&name).into_owned());
            }
        }

        drop(conn.destroy_window(window));
        drop(conn.flush());
        return Ok(formats);
    }

    drop(conn.destroy_window(window));
    drop(conn.flush());
    Ok(Vec::new())
}

fn image_png_bytes(bytes: &Bytes, mime: &mime::Mime) -> Vec<u8> {
    if *mime == mime::IMAGE_PNG {
        return bytes.to_vec();
    }
    // Best effort: convert to PNG for X11 image/png target.
    image::load_from_memory(bytes)
        .ok()
        .and_then(|img| {
            let mut png = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .ok()
                .map(|()| png)
        })
        .unwrap_or_else(|| bytes.to_vec())
}

fn claim(kind: ClipboardKind, content: ClipboardContent) -> Result<ClaimedSelection, Error> {
    let (conn, _screen, window, atoms) = open(None)?;
    let selection = atoms.selection(kind);
    let set_cookie = conn
        .set_selection_owner(window, selection, CURRENT_TIME)
        .context(error::ConnectionSnafu)?;
    drop(set_cookie);
    conn.flush().context(error::ConnectionSnafu)?;

    let owner = conn
        .get_selection_owner(selection)
        .context(error::ConnectionSnafu)?
        .reply()
        .context(error::ReplySnafu)?
        .owner;
    if owner != window {
        return Err(Error::ContentNotAvailable);
    }

    let data: HashMap<Atom, Vec<u8>> = match content {
        ClipboardContent::Plaintext(text) => {
            let bytes = text.into_bytes();
            HashMap::from([
                (atoms.utf8_string, bytes.clone()),
                (atoms.text_plain_utf8, bytes.clone()),
                (atoms.text, bytes),
            ])
        }
        ClipboardContent::Image { bytes, mime, .. } => {
            HashMap::from([(atoms.png, image_png_bytes(&bytes, &mime))])
        }
    };

    Ok(ClaimedSelection { conn, window, selection, atoms, data })
}

fn serve_loop(claimed: ClaimedSelection) {
    let ClaimedSelection { conn, window, selection, atoms, data } = claimed;
    let deadline = Instant::now() + Duration::from_hours(24);
    while Instant::now() < deadline {
        let event = match conn.poll_for_event() {
            Ok(Some(event)) => event,
            Ok(None) => {
                thread::sleep(Duration::from_millis(10));
                continue;
            }
            Err(_) => break,
        };
        let Event::SelectionRequest(req) = event else { continue };
        if req.selection != selection {
            continue;
        }
        let mut property = req.property;
        if property == Atom::from(AtomEnum::NONE) {
            property = req.target;
        }

        if req.target == atoms.targets {
            let targets = targets_reply(&atoms);
            drop(conn.change_property32(
                PropMode::REPLACE,
                req.requestor,
                property,
                AtomEnum::ATOM,
                &targets,
            ));
        } else if let Some(bytes) = data.get(&req.target) {
            let format = 8u8;
            drop(conn.change_property(
                PropMode::REPLACE,
                req.requestor,
                property,
                req.target,
                format,
                bytes.len().try_into().unwrap_or(u32::MAX),
                bytes,
            ));
        } else {
            property = Atom::from(AtomEnum::NONE);
            let _unused_name = atom_name(&conn, req.target);
        }

        let notify = xproto::SelectionNotifyEvent {
            response_type: xproto::SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: req.time,
            requestor: req.requestor,
            selection: req.selection,
            target: req.target,
            property,
        };
        drop(conn.send_event(false, req.requestor, EventMask::NO_EVENT, notify));
        drop(conn.flush());
        // If selection was replaced by another owner, stop serving.
        if let Ok(cookie) = conn.get_selection_owner(selection)
            && let Ok(reply) = cookie.reply()
            && reply.owner != window
        {
            break;
        }
    }
    drop(conn.destroy_window(window));
    drop(conn.flush());
}

fn intern_atom(conn: &RustConnection, name: &[u8]) -> Result<Atom, Error> {
    conn.intern_atom(false, name)
        .map_err(|source| Error::Connection { source })?
        .reply()
        .map_err(|source| Error::Reply { source })
        .map(|r| r.atom)
}

fn open(
    display_name: Option<&str>,
) -> Result<(RustConnection, usize, xproto::Window, Atoms), Error> {
    let (conn, screen_num) = RustConnection::connect(display_name).context(error::ConnectSnafu)?;
    let window = conn.generate_id().context(error::GenerateIdSnafu)?;
    let screen = &conn.setup().roots[screen_num];
    conn.create_window(
        COPY_DEPTH_FROM_PARENT,
        window,
        screen.root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        screen.root_visual,
        &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
    )
    .context(error::CreateWindowSnafu)
    .map(|_| ())?;
    conn.flush().context(error::ConnectionSnafu)?;
    let atoms = Atoms::intern(&conn)?;
    Ok((conn, screen_num, window, atoms))
}

fn read_property(
    conn: &RustConnection,
    window: xproto::Window,
    property: Atom,
    target: Atom,
) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    let mut offset: u32 = 0;
    let chunk: u32 = 1024 * 64;
    loop {
        let reply = conn
            .get_property(false, window, property, AtomEnum::NONE, offset, chunk)
            .context(error::ConnectionSnafu)?
            .reply()
            .context(error::ReplySnafu)?;
        if reply.type_ == Atom::from(AtomEnum::NONE) {
            break;
        }
        if reply.type_ == target
            || target == Atom::from(AtomEnum::NONE)
            || reply.type_ == Atom::from(AtomEnum::ATOM)
        {
            bytes.extend_from_slice(&reply.value);
            let len = u32::try_from(reply.value.len()).unwrap_or(u32::MAX);
            if len < chunk * 4 {
                break;
            }
            offset += (chunk).max(1);
            continue;
        }
        // Different type than requested; return what we got (best-effort) if
        // non-empty.
        if !reply.value.is_empty() {
            bytes.extend_from_slice(&reply.value);
        }
        break;
    }
    Ok(bytes)
}

fn wait_for_selection_notify(
    conn: &RustConnection,
    window: xproto::Window,
    selection: Atom,
    target: Atom,
    property: Atom,
) -> Result<Option<xproto::GetPropertyReply>, Error> {
    let deadline = Instant::now() + LONG_TIMEOUT;
    while Instant::now() < deadline {
        let Some(event) = conn.poll_for_event().context(error::ConnectionSnafu)? else {
            thread::sleep(SHORT_SLEEP);
            continue;
        };
        if let Event::SelectionNotify(ev) = event {
            if ev.requestor != window || ev.selection != selection || ev.target != target {
                continue;
            }
            if ev.property == Atom::from(AtomEnum::NONE) {
                return Ok(None);
            }
            let prop = conn
                .get_property(false, window, property, AtomEnum::NONE, 0, u32::MAX / 4)
                .context(error::ConnectionSnafu)?
                .reply()
                .context(error::ReplySnafu)?;
            return Ok(Some(prop));
        }
    }
    Ok(None)
}

fn read_selection(
    conn: &RustConnection,
    window: xproto::Window,
    atoms: &Atoms,
    kind: ClipboardKind,
    target: Atom,
) -> Result<Vec<u8>, Error> {
    let selection = atoms.selection(kind);
    conn.delete_property(window, atoms.property).context(error::ConnectionSnafu).map(|_| ())?;
    conn.convert_selection(window, selection, target, atoms.property, CURRENT_TIME)
        .context(error::ConnectionSnafu)
        .map(|_| ())?;
    conn.flush().context(error::ConnectionSnafu)?;

    let Some(prop) = wait_for_selection_notify(conn, window, selection, target, atoms.property)?
    else {
        return Err(Error::ContentNotAvailable);
    };
    if prop.type_ == atoms.incr {
        // Basic INCR support.
        conn.delete_property(window, atoms.property).context(error::ConnectionSnafu).map(|_| ())?;
        conn.flush().context(error::ConnectionSnafu)?;
        let mut out = Vec::new();
        let deadline = Instant::now() + LONG_TIMEOUT;
        while Instant::now() < deadline {
            let Some(event) = conn.poll_for_event().context(error::ConnectionSnafu)? else {
                thread::sleep(SHORT_SLEEP);
                continue;
            };
            if let Event::PropertyNotify(ev) = event {
                if ev.window != window
                    || ev.atom != atoms.property
                    || ev.state != Property::NEW_VALUE
                {
                    continue;
                }
                let chunk = conn
                    .get_property(true, window, atoms.property, AtomEnum::NONE, 0, u32::MAX / 4)
                    .context(error::ConnectionSnafu)?
                    .reply()
                    .context(error::ReplySnafu)?;
                if chunk.value.is_empty() {
                    return Ok(out);
                }
                out.extend_from_slice(&chunk.value);
            }
        }
        return Err(Error::ContentNotAvailable);
    }

    if prop.format == 0 {
        return Err(Error::ContentNotAvailable);
    }
    // If value was truncated by get_property above, fetch remaining.
    if prop.bytes_after > 0 {
        return read_property(conn, window, atoms.property, prop.type_);
    }
    Ok(prop.value)
}

fn atom_name(conn: &RustConnection, atom: Atom) -> Option<String> {
    let reply = conn.get_atom_name(atom).ok()?.reply().ok()?;
    String::from_utf8(reply.name).ok()
}

fn targets_reply(atoms: &Atoms) -> Vec<Atom> {
    vec![atoms.targets, atoms.utf8_string, atoms.text_plain_utf8, atoms.text, atoms.png]
}
