use super::page_name;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

// Solid archives need a sequential pass. Keep encoded pages in an anonymous
// file, never using member names as filesystem destinations.
pub(super) struct Packed {
    file: File,
    pub pages: BTreeMap<PathBuf, (u64, u64)>,
}

impl Packed {
    pub fn read(&mut self, path: &Path) -> io::Result<Vec<u8>> {
        let &(start, len) = self.pages.get(path).ok_or(io::ErrorKind::NotFound)?;
        self.file.seek(SeekFrom::Start(start))?;
        let mut bytes = vec![0; len as usize];
        self.file.read_exact(&mut bytes)?;
        Ok(bytes)
    }

    pub fn open(
        path: &Path,
        password: Option<&str>,
        cancel: &impl Fn() -> bool,
    ) -> anyhow::Result<Self> {
        let mut cache = Self {
            file: tempfile::tempfile()?,
            pages: BTreeMap::new(),
        };
        let mut total = 0u64;
        let mut reserve = |size: u64| -> io::Result<()> {
            if cancel() {
                return Err(io::Error::other("Cancelled"));
            }
            total = total.saturating_add(size);
            if total > 8 << 30 {
                return Err(io::Error::other("Archive exceeds 8 GiB"));
            }
            Ok(())
        };
        let mut add = |name: &str,
                       size: u64,
                       copy: &mut dyn FnMut(&mut dyn Write) -> io::Result<()>|
         -> io::Result<()> {
            let name = name.replace('\\', "/");
            let name = name.trim_start_matches("./");
            if !page_name(name) {
                return Ok(());
            }
            let key = path.join(name);
            if cache.pages.contains_key(&key) {
                return Ok(());
            }
            if size > 256 << 20 {
                return Err(io::Error::other("Page exceeds 256 MiB"));
            }
            let start = cache.file.stream_position()?;
            let mut output = Bounded {
                file: &mut cache.file,
                left: size,
                cancel,
            };
            copy(&mut output)?;
            if output.left != 0 {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            cache.pages.insert(key, (start, size));
            Ok(())
        };
        let file = File::open(path)?;
        match path.extension().unwrap().to_ascii_lowercase().to_str() {
            Some("rar" | "cbr") => {
                let map_error = |e: rars::Error| match e.kind() {
                    rars::ErrorKind::PasswordRequired | rars::ErrorKind::BadPassword => {
                        anyhow::Error::new(super::PasswordNeeded(password.is_some()))
                    }
                    _ => e.into(),
                };
                let mut options = rars::ArchiveReadOptions::default()
                    .with_max_member_output_bytes(256 << 20)
                    .with_max_total_output_bytes(8 << 30)
                    .with_max_reader_workspace_bytes(512 << 20);
                options.password = password.map(str::as_bytes);
                let rar = rars::ArchiveReader::read_reader_with_options(file, options)
                    .map_err(map_error)?;
                let mut selected = BTreeMap::new();
                for (index, member) in rar.members().enumerate() {
                    let meta = member.meta;
                    reserve(meta.unpacked_size)?;
                    let name = String::from_utf8_lossy(&meta.name).replace('\\', "/");
                    if meta.is_directory
                        || meta.is_redirection
                        || !page_name(name.trim_start_matches("./"))
                    {
                        continue;
                    }
                    if meta.is_encrypted && password.is_none() {
                        return Err(super::PasswordNeeded(false).into());
                    }
                    selected.insert(index, (name, meta.unpacked_size));
                }
                // A single decoder pass preserves the history of solid RAR archives.
                let indices = selected.keys().copied().collect::<Vec<_>>();
                for item in rar
                    .read_members_iter(&indices, options)
                    .map_err(map_error)?
                {
                    let (index, bytes) = item.map_err(map_error)?;
                    let (name, size) = &selected[&index];
                    add(name, *size, &mut |out| out.write_all(&bytes))?;
                }
            }
            Some("7z" | "cb7") => {
                let map_error = |e: sevenz_rust2::Error| match e {
                    sevenz_rust2::Error::PasswordRequired
                    | sevenz_rust2::Error::MaybeBadPassword(_) => {
                        anyhow::Error::new(super::PasswordNeeded(password.is_some()))
                    }
                    _ => e.into(),
                };
                let mut seven = sevenz_rust2::ArchiveReader::new(
                    file,
                    password
                        .map(sevenz_rust2::Password::from)
                        .unwrap_or_default(),
                )
                .map_err(map_error)?;
                if password.is_none()
                    && (0..seven.archive().files.len())
                        .any(|i| seven.archive().is_file_encrypted(i))
                {
                    return Err(super::PasswordNeeded(false).into());
                }
                for entry in &seven.archive().files {
                    reserve(entry.size())?;
                }
                seven
                    .for_each_entries(|entry, input| {
                        if cancel() {
                            return Err(io::Error::other("Cancelled").into());
                        }
                        if !entry.is_directory() {
                            add(entry.name(), entry.size(), &mut |out| {
                                io::copy(input, out).map(|_| ())
                            })?;
                        }
                        Ok(true)
                    })
                    .map_err(map_error)?;
            }
            _ => {
                for entry in tar::Archive::new(file).entries()? {
                    let mut entry = entry?;
                    reserve(entry.size())?;
                    if entry.header().entry_type().is_file() {
                        let name = entry.path()?.to_string_lossy().into_owned();
                        add(&name, entry.size(), &mut |out| {
                            io::copy(&mut entry, out).map(|_| ())
                        })?;
                    }
                }
            }
        }
        Ok(cache)
    }
}

struct Bounded<'a> {
    file: &'a mut File,
    left: u64,
    cancel: &'a dyn Fn() -> bool,
}
impl Write for Bounded<'_> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if (self.cancel)() {
            return Err(io::Error::other("Cancelled"));
        }
        if data.len() as u64 > self.left {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let n = self.file.write(data)?;
        self.left -= n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Book, Decoder};
    use std::fs;

    #[test]
    fn mixed_archives_sort_and_revisit_nested_pages() -> anyhow::Result<()> {
        let root = tempfile::tempdir()?;
        for (format, alias) in [("7z", "CB7"), ("rar", "CBR"), ("tar", "CBT")] {
            for ext in [format, alias] {
                fs::copy(
                    format!("tests/fixtures/pages.{format}"),
                    root.path().join(format!("chapter.{ext}")),
                )?;
            }
        }
        let book = Book::scan(root.path(), &|| false)?.unwrap();
        assert_eq!(book.chapters.len(), 6);
        let mut decoder = Decoder::default();
        for chapter in book.chapters {
            let pages = decoder.pages(&chapter, || false)?;
            assert_eq!(pages.len(), 2, "{chapter:?}");
            for i in [1, 0, 1] {
                let page = &pages[i];
                assert_eq!(page.size, [[2, 3], [10, 3]][i]);
                assert_eq!(
                    decoder.band(&page.path, page.size, 0)?.get_pixel(0, 0).0,
                    [255, 0, 0, 255]
                );
            }
        }
        Ok(())
    }
}
