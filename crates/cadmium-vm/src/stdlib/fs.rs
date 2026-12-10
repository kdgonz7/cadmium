use super::*;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct FsModule;

fn as_content<'a>(a: &'a [Value], i: usize, what: &str) -> VmResult<&'a [u8]> {
    match a.get(i) {
        Some(Value::Str(s)) => Ok(s.as_bytes()),
        Some(Value::Bytes(b)) | Some(Value::Shared(b)) => Ok(b),
        Some(other) => Err(VmError::rt(format!("{what}: expected str or bytes, got {}", other.type_name()))),
        None => Err(VmError::rt(format!("{what}: missing argument {}", i + 1))),
    }
}

impl StdModule for FsModule {
    fn name(&self) -> &'static str {
        "fs"
    }

    fn install(&self, lib: &mut Stdlib) {
        lib.namespace("fs", "Filesystem operations.", |ns| {
            ns.register("read", Arity::Exactly(1), "fs.read(path) -> str", "Reads a UTF-8 text file.", |_c, a| {
                let p = arg_str(a, 0, "fs.read")?;
                std::fs::read_to_string(p).map(Value::str).map_err(|e| VmError::rt(format!("fs.read({p}): {e}")))
            });
            ns.register("read_bytes", Arity::Exactly(1), "fs.read_bytes(path) -> bytes", "Reads raw bytes from a file.", |_c, a| {
                let p = arg_str(a, 0, "fs.read_bytes")?;
                std::fs::read(p).map(Value::bytes).map_err(|e| VmError::rt(format!("fs.read_bytes({p}): {e}")))
            });
            ns.register("write", Arity::Exactly(2), "fs.write(path, content)", "Writes str or bytes to a file (creating or truncating).", |_c, a| {
                let p = arg_str(a, 0, "fs.write")?;
                let data = as_content(a, 1, "fs.write")?;
                std::fs::write(p, data).map_err(|e| VmError::rt(format!("fs.write({p}): {e}")))?;
                Ok(Value::Null)
            });
            ns.register("append", Arity::Exactly(2), "fs.append(path, content)", "Appends str or bytes to a file (creating if absent).", |_c, a| {
                let p = arg_str(a, 0, "fs.append")?;
                let data = as_content(a, 1, "fs.append")?;
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(p)
                    .map_err(|e| VmError::rt(format!("fs.append({p}): {e}")))?;
                f.write_all(data).map_err(|e| VmError::rt(format!("fs.append({p}): {e}")))?;
                Ok(Value::Null)
            });
            ns.register("exists", Arity::Exactly(1), "fs.exists(path) -> bool", "Returns true if the path exists.", |_c, a| {
                let p = arg_str(a, 0, "fs.exists")?;
                Ok(Value::Bool(Path::new(p).exists()))
            });
            ns.register("is_file", Arity::Exactly(1), "fs.is_file(path) -> bool", "Returns true if path is a regular file.", |_c, a| {
                let p = arg_str(a, 0, "fs.is_file")?;
                Ok(Value::Bool(Path::new(p).is_file()))
            });
            ns.register("is_dir", Arity::Exactly(1), "fs.is_dir(path) -> bool", "Returns true if path is a directory.", |_c, a| {
                let p = arg_str(a, 0, "fs.is_dir")?;
                Ok(Value::Bool(Path::new(p).is_dir()))
            });
            ns.register("mkdir", Arity::Exactly(1), "fs.mkdir(path)", "Creates directory and any missing parent directories.", |_c, a| {
                let p = arg_str(a, 0, "fs.mkdir")?;
                std::fs::create_dir_all(p).map_err(|e| VmError::rt(format!("fs.mkdir({p}): {e}")))?;
                Ok(Value::Null)
            });
            ns.register("remove", Arity::Exactly(1), "fs.remove(path)", "Removes a file.", |_c, a| {
                let p = arg_str(a, 0, "fs.remove")?;
                std::fs::remove_file(p).map_err(|e| VmError::rt(format!("fs.remove({p}): {e}")))?;
                Ok(Value::Null)
            });
            ns.register("remove_dir", Arity::Exactly(1), "fs.remove_dir(path)", "Recursively removes a directory.", |_c, a| {
                let p = arg_str(a, 0, "fs.remove_dir")?;
                std::fs::remove_dir_all(p).map_err(|e| VmError::rt(format!("fs.remove_dir({p}): {e}")))?;
                Ok(Value::Null)
            });
            ns.register("rename", Arity::Exactly(2), "fs.rename(from, to)", "Renames or moves a file or directory.", |_c, a| {
                let from = arg_str(a, 0, "fs.rename")?;
                let to = arg_str(a, 1, "fs.rename")?;
                std::fs::rename(from, to).map_err(|e| VmError::rt(format!("fs.rename({from}, {to}): {e}")))?;
                Ok(Value::Null)
            });
            ns.register("copy", Arity::Exactly(2), "fs.copy(from, to) -> int", "Copies a file and returns bytes copied.", |_c, a| {
                let from = arg_str(a, 0, "fs.copy")?;
                let to = arg_str(a, 1, "fs.copy")?;
                let n = std::fs::copy(from, to).map_err(|e| VmError::rt(format!("fs.copy({from}, {to}): {e}")))?;
                Ok(Value::Int(n as i64))
            });
            ns.register("list_dir", Arity::Exactly(1), "fs.list_dir(path) -> list", "Returns sorted entry names in directory.", |_c, a| {
                let p = arg_str(a, 0, "fs.list_dir")?;
                let rd = std::fs::read_dir(p).map_err(|e| VmError::rt(format!("fs.list_dir({p}): {e}")))?;
                let mut names = Vec::new();
                for entry in rd {
                    let entry = entry.map_err(|e| VmError::rt(format!("fs.list_dir({p}): {e}")))?;
                    names.push(entry.file_name().to_string_lossy().into_owned());
                }
                names.sort();
                Ok(Value::List(Arc::new(names.into_iter().map(Value::str).collect())))
            });
            ns.register("stat", Arity::Exactly(1), "fs.stat(path) -> map", "Returns file metadata map {size, is_file, is_dir, readonly}.", |_c, a| {
                let p = arg_str(a, 0, "fs.stat")?;
                let meta = std::fs::metadata(p).map_err(|e| VmError::rt(format!("fs.stat({p}): {e}")))?;
                let mut m = BTreeMap::new();
                m.insert("is_dir".to_string(), Value::Bool(meta.is_dir()));
                m.insert("is_file".to_string(), Value::Bool(meta.is_file()));
                m.insert("readonly".to_string(), Value::Bool(meta.permissions().readonly()));
                m.insert("size".to_string(), Value::Int(meta.len() as i64));
                Ok(Value::Map(Arc::new(m)))
            });
            ns.register("temp_dir", Arity::Exactly(0), "fs.temp_dir() -> str", "Returns the OS temporary directory path.", |_c, _a| {
                Ok(Value::str(std::env::temp_dir().to_string_lossy()))
            });
        });

        lib.namespace("path", "Path manipulation utilities.", |ns| {
            ns.register("join", Arity::AtLeast(1), "path.join(...parts) -> str", "Joins path segments.", |_c, a| {
                let mut pb = PathBuf::new();
                for i in 0..a.len() {
                    pb.push(arg_str(a, i, "path.join")?);
                }
                Ok(Value::str(pb.to_string_lossy()))
            });
            ns.register("basename", Arity::Exactly(1), "path.basename(p) -> str", "Returns the final path component.", |_c, a| {
                let p = arg_str(a, 0, "path.basename")?;
                let name = Path::new(p).file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                Ok(Value::str(name))
            });
            ns.register("dirname", Arity::Exactly(1), "path.dirname(p) -> str", "Returns the parent directory path.", |_c, a| {
                let p = arg_str(a, 0, "path.dirname")?;
                let parent = Path::new(p).parent().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                Ok(Value::str(parent))
            });
            ns.register("ext", Arity::Exactly(1), "path.ext(p) -> str", "Returns the file extension without the leading dot.", |_c, a| {
                let p = arg_str(a, 0, "path.ext")?;
                let ext = Path::new(p).extension().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                Ok(Value::str(ext))
            });
        });
    }
}
