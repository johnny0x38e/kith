use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead as _, BufReader, Read as _, Seek as _, SeekFrom, Write as _};
use std::path::Path;
use std::time::Duration;

fn tail(file: &mut File, count: usize, out: &mut impl io::Write) -> io::Result<()> {
    if count == 0 {
        file.seek(SeekFrom::End(0))?;
        return Ok(());
    }
    let mut lines = VecDeque::with_capacity(count);
    let mut reader = BufReader::new(file);
    loop {
        let mut line = Vec::new();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if lines.len() == count {
            lines.pop_front();
        }
        lines.push_back(line);
    }
    for line in lines {
        out.write_all(&line)?;
    }
    Ok(())
}

fn rotated(old: &std::fs::Metadata, new: &std::fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        (old.dev(), old.ino()) != (new.dev(), new.ino())
    }
    #[cfg(not(unix))]
    {
        old.created().ok() != new.created().ok()
    }
}

pub fn logs(home: &Path, count: usize, follow: bool) -> anyhow::Result<()> {
    let path = kith_paths::data(home).join("logs/kithd.log");
    let mut stdout = io::stdout().lock();
    let mut file = match File::open(&path) {
        Ok(mut file) => {
            tail(&mut file, count, &mut stdout)?;
            stdout.flush()?;
            Some(file)
        }
        Err(err) if follow && err.kind() == io::ErrorKind::NotFound => None,
        Err(err) => anyhow::bail!("{}: {err}", path.display()),
    };
    if !follow {
        return Ok(());
    }
    let mut buf = [0; 8192];
    loop {
        if let Some(current) = &mut file {
            let n = current.read(&mut buf)?;
            if n != 0 {
                stdout.write_all(&buf[..n])?;
                stdout.flush()?;
                continue;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
        let metadata = match path.metadata() {
            Ok(metadata) => metadata,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        if let Some(current) = &mut file
            && !rotated(&current.metadata()?, &metadata)
            && current.stream_position()? <= metadata.len()
        {
            continue;
        }
        file = match File::open(&path) {
            Ok(file) => Some(file),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn last_lines_include_an_unterminated_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log");
        std::fs::write(&path, "one\ntwo\nthree").unwrap();
        for (count, expected) in [(0, ""), (2, "two\nthree"), (4, "one\ntwo\nthree")] {
            let mut output = Vec::new();
            tail(&mut File::open(&path).unwrap(), count, &mut output).unwrap();
            assert_eq!(output, expected.as_bytes());
        }
    }
}
