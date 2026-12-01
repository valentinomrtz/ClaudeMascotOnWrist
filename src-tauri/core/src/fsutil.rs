//! Utilidades de fichero: escritura atómica y lectura con límite.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_sibling(path: &Path) -> io::Result<PathBuf> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "ruta sin nombre de fichero"))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut tmp = name.to_os_string();
    tmp.push(format!(".tow-tmp-{}-{}-{}", std::process::id(), nanos, n));
    Ok(path.with_file_name(tmp))
}

/// Escribe `data` en `path` de forma atómica: fichero temporal en el mismo
/// directorio + `rename` (que en Windows reemplaza el destino con
/// `MoveFileExW(MOVEFILE_REPLACE_EXISTING)`). Crea el directorio si falta.
pub fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir)?;
        }
    }
    let tmp = temp_sibling(path)?;
    let result = (|| {
        let mut f = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Lee como máximo `limit` bytes. Devuelve `Ok(None)` si el fichero no
/// existe y error `InvalidData` si es más grande que el límite.
pub fn read_limited(path: &Path, limit: u64) -> io::Result<Option<Vec<u8>>> {
    let f = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    let mut buf = Vec::new();
    f.take(limit + 1).read_to_end(&mut buf)?;
    if buf.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "fichero demasiado grande",
        ));
    }
    Ok(Some(buf))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn atomic_write_creates_dir_and_replaces() {
        let t = TempDir::new();
        let p = t.path().join("a/b/f.json");
        write_atomic(&p, b"uno").unwrap();
        write_atomic(&p, b"dos").unwrap();
        assert_eq!(fs::read(&p).unwrap(), b"dos");
        // no quedan temporales
        let n = fs::read_dir(p.parent().unwrap()).unwrap().count();
        assert_eq!(n, 1);
    }

    #[test]
    fn read_limited_behaviour() {
        let t = TempDir::new();
        let p = t.path().join("f");
        assert!(read_limited(&p, 4).unwrap().is_none());
        fs::write(&p, b"1234").unwrap();
        assert_eq!(read_limited(&p, 4).unwrap().unwrap(), b"1234");
        fs::write(&p, b"12345").unwrap();
        assert!(read_limited(&p, 4).is_err());
    }
}
