//! Meeting minutes are a separate, explicitly generated document. The journal
//! and the human-readable transcript remain untouched on every generation.
use super::*;
use sha2::{Digest, Sha256};

const NAME: &str = "minutes.md";
const HEADER: &str = "---\nwisp_minutes: ";

#[derive(Serialize, Deserialize)]
struct Origin {
    source_sha256: String,
    provider: String,
    model: String,
}

#[derive(Serialize, Debug)]
pub struct Document {
    pub path: PathBuf,
    pub body: String,
    pub model: String,
    pub stale: bool,
    pub revision: String,
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn existing(dir: &Path) -> io::Result<Option<String>> {
    let path = checked(dir.join(NAME))?;
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text.replace("\r\n", "\n"))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn parse(text: &str) -> io::Result<(Origin, &str)> {
    let (meta, body) = text
        .strip_prefix(HEADER)
        .and_then(|s| s.split_once("\n---\n"))
        .ok_or_else(|| io::Error::other("minutes-conflict"))?;
    let origin = serde_json::from_str(meta).map_err(|_| io::Error::other("minutes-conflict"))?;
    Ok((origin, body.trim()))
}

pub(super) fn remove_owned(dir: &Path) -> io::Result<()> {
    // A meeting folder may also contain a user's hand-written minutes.md.
    match existing(dir) {
        Ok(Some(text)) if parse(&text).is_ok() => fs::remove_file(dir.join(NAME)),
        Ok(_) => Ok(()),
        Err(e)
            if matches!(
                e.kind(),
                ErrorKind::InvalidData | ErrorKind::InvalidInput | ErrorKind::IsADirectory
            ) =>
        {
            Ok(())
        }
        Err(e) => Err(e),
    }
}

fn transcript(mut snap: Snapshot) -> io::Result<String> {
    if snap.segments.is_empty() || checked(snap.dir.join(PENDING))?.try_exists()? {
        return Err(io::Error::other("minutes-unfinished"));
    }
    // Re-render the current names and timestamps from the journal. Never feed a prior
    // summary or arbitrary edits to an exported Markdown file back to the model.
    snap.meta.summary = None;
    Ok(format_markdown_with_aliases(
        &snap.segments,
        &snap.meta,
        &snap.aliases,
    ))
}

pub fn read(root: &Path, id: &str) -> io::Result<Option<Document>> {
    let dir = directory(root, id)?;
    let Some(text) = existing(&dir)? else {
        return Ok(None);
    };
    let (origin, body) = parse(&text)?;
    let source = transcript(load(root, id)?)?;
    Ok(Some(Document {
        path: dir.join(NAME),
        body: body.to_owned(),
        model: origin.model,
        stale: origin.source_sha256 != digest(&source),
        revision: digest(&text),
    }))
}

/// Capture the version being summarized while holding the archive's file lock.
/// Do not hold a filesystem or database lock while waiting for the model.
pub struct Draft {
    id: String,
    previous: Option<String>,
    pub input: String,
}

impl Draft {
    pub fn prepare(
        root: &Path,
        note: &crate::Note,
        rows: &[crate::Segment],
        previous: Option<String>,
    ) -> io::Result<Self> {
        let dir = directory(root, &note.id)?;
        check_version(&dir, previous.as_deref())?;
        let snap = if dir.try_exists()? {
            load(root, &note.id)?
        } else {
            // Older SQLite-only notes get the same atomic migration as a speaker edit.
            rename_stored(root, note, rows, &Aliases::new())?
        };
        if snap.segments.len() != rows.len()
            || rows.len() as i64 != note.segment_count
            || markdown_path(root, &note.id)?.is_none()
        {
            return Err(io::Error::other("minutes-unfinished"));
        }
        Ok(Self {
            id: note.id.clone(),
            previous,
            input: transcript(snap)?,
        })
    }

    /// Recheck both the source and the previous output after inference, under the
    /// same lock as rename/delete. A failed attempt never erases existing minutes.
    pub fn publish(
        self,
        root: &Path,
        provider: String,
        model: String,
        reply: &str,
    ) -> io::Result<Document> {
        let body = reply.trim();
        if body.is_empty() {
            return Err(io::Error::other("minutes-empty"));
        }
        let dir = directory(root, &self.id)?;
        if !dir.try_exists()? || transcript(load(root, &self.id)?)? != self.input {
            return Err(io::Error::other("minutes-changed"));
        }
        check_version(&dir, self.previous.as_deref())?;
        let origin = Origin {
            source_sha256: digest(&self.input),
            provider,
            model,
        };
        let text = format!(
            "{HEADER}{}\n---\n\n{body}\n",
            serde_json::to_string(&origin)?
        )
        .replace("\r\n", "\n");
        replace(&dir, NAME, text.as_bytes())?;
        Ok(Document {
            path: dir.join(NAME),
            body: body.to_owned(),
            model: origin.model,
            stale: false,
            revision: digest(&text),
        })
    }
}

fn check_version(dir: &Path, previous: Option<&str>) -> io::Result<()> {
    let text = existing(dir)?;
    if let Some(ref text) = text {
        parse(text)?;
    }
    if text.as_deref().map(digest).as_deref() != previous {
        return Err(io::Error::other("minutes-changed"));
    }
    Ok(())
}
