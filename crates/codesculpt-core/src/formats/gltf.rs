//! `.gltf` import: the JSON form of glTF 2.0, with its buffers in `.bin` files next to it or in
//! `data:` URIs. It is packed into one binary glTF (every buffer in one BIN chunk) and read by the
//! `.glb` importer, so both forms load the same way.
//!
//! Buffer files are read only by a relative path below the `.gltf`'s own folder (no scheme, no
//! absolute path, no `..`), through the caller's reader, which applies the same folder rules and
//! size limit as `load()`; nothing is fetched from the network.

use serde_json::Value;

/// Largest `.gltf` JSON and largest sum of its buffers, as for `.glb`.
const MAX_BYTES: usize = 32 * 1024 * 1024;

/// The relative path a buffer `uri` names (percent-decoded, `/`-separated), or why it is refused.
pub fn buffer_path(uri: &str) -> Result<String, String> {
    let refuse = |why: &str| Err(format!("glTF buffer uri '{uri}' {why}; only files next to the .gltf (or below its folder) and data: URIs are read"));
    if uri.is_empty() {
        return refuse("is empty");
    }
    if uri.contains("://") || uri.split(['/', '\\']).next().is_some_and(|first| first.contains(':')) {
        return refuse("names a scheme or drive");
    }
    let mut bytes = Vec::with_capacity(uri.len());
    let raw = uri.as_bytes();
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' {
            let hex = raw.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
            match hex {
                Some(b) => {
                    bytes.push(b);
                    i += 3;
                    continue;
                }
                None => return refuse("has a bad %-escape"),
            }
        }
        bytes.push(raw[i]);
        i += 1;
    }
    let path = String::from_utf8(bytes).map_err(|_| format!("glTF buffer uri '{uri}' is not UTF-8"))?.replace('\\', "/");
    if path.starts_with('/') || path.contains('\0') {
        return refuse("is an absolute path");
    }
    if path.split('/').any(|seg| seg == "..") {
        return refuse("leaves the .gltf's folder");
    }
    Ok(path.trim_start_matches("./").to_string())
}

/// The bytes of a `data:` URI (base64 only).
fn data_uri(uri: &str) -> Result<Vec<u8>, String> {
    let (head, data) = uri.split_once(',').ok_or("glTF data: URI has no ','")?;
    if !head.ends_with(";base64") {
        return Err("glTF data: URI is not base64".into());
    }
    base64_decode(data)
}

fn base64_decode(s: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\n' | b'\r' | b'\t' => continue,
            _ => return Err("glTF data: URI has a character outside base64".into()),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
        if out.len() > MAX_BYTES {
            return Err(format!("glTF buffers exceed max size ({MAX_BYTES} bytes)"));
        }
    }
    Ok(out)
}

/// Pack a `.gltf` (its JSON bytes) into `.glb` bytes. `read_file` returns the bytes of a buffer
/// file by its relative path from [`buffer_path`] (at most `MAX_BYTES + 1` of them).
pub fn gltf_to_glb(json: &[u8], read_file: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>) -> Result<Vec<u8>, String> {
    if json.len() > MAX_BYTES {
        return Err(format!("glTF exceeds max size ({MAX_BYTES} bytes)"));
    }
    if json.starts_with(b"glTF") {
        return Err("this .gltf is a binary glTF; name it .glb".into());
    }
    let mut doc: Value = serde_json::from_slice(json).map_err(|e| format!("glTF JSON parse: {e}"))?;
    let buffers = doc.get("buffers").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut bin: Vec<u8> = Vec::new();
    let mut base: Vec<usize> = Vec::with_capacity(buffers.len());
    for (i, b) in buffers.iter().enumerate() {
        let declared = b.get("byteLength").and_then(Value::as_u64).ok_or_else(|| format!("glTF buffer {i} has no byteLength"))?;
        let declared = usize::try_from(declared).map_err(|_| format!("glTF buffer {i} is too large"))?;
        let uri = b.get("uri").and_then(Value::as_str).ok_or_else(|| format!("glTF buffer {i} has no uri (only a .glb may embed its buffer)"))?;
        let data = if uri.starts_with("data:") { data_uri(uri)? } else { read_file(&buffer_path(uri)?)? };
        if data.len() < declared {
            return Err(format!("glTF buffer {i} ('{}') holds {} bytes, less than its byteLength {declared}", short_uri(uri), data.len()));
        }
        while bin.len() % 8 != 0 {
            bin.push(0);
        }
        base.push(bin.len());
        bin.extend_from_slice(&data[..declared]);
        if bin.len() > MAX_BYTES {
            return Err(format!("glTF buffers exceed max size ({MAX_BYTES} bytes)"));
        }
    }
    if let Some(views) = doc.get_mut("bufferViews").and_then(Value::as_array_mut) {
        for (i, v) in views.iter_mut().enumerate() {
            let b = v.get("buffer").and_then(Value::as_u64).unwrap_or(0) as usize;
            let at = *base.get(b).ok_or_else(|| format!("glTF bufferView {i} names buffer {b}, which does not exist"))?;
            let off = v.get("byteOffset").and_then(Value::as_u64).unwrap_or(0) as usize;
            v["buffer"] = Value::from(0);
            v["byteOffset"] = Value::from(at + off);
        }
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    doc["buffers"] = serde_json::json!([{ "byteLength": bin.len() }]);
    let mut js = serde_json::to_vec(&doc).map_err(|e| format!("glTF JSON: {e}"))?;
    while js.len() % 4 != 0 {
        js.push(b' ');
    }
    let total = 12 + 8 + js.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(b"glTF");
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(js.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"JSON");
    glb.extend_from_slice(&js);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(b"BIN\0");
    glb.extend_from_slice(&bin);
    Ok(glb)
}

fn short_uri(uri: &str) -> &str {
    if uri.starts_with("data:") { "data: URI" } else { uri }
}

/// The key of a buffer file next to the `.gltf` keyed `gltf_key` (an asset name or path):
/// the `.gltf`'s folder joined with `rel`.
pub fn sibling_key(gltf_key: &str, rel: &str) -> String {
    match gltf_key.rfind(['/', '\\']) {
        Some(i) => format!("{}/{rel}", &gltf_key[..i]),
        None => rel.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffer_paths_stay_below_the_gltf_folder() {
        assert_eq!(buffer_path("model.bin").unwrap(), "model.bin");
        assert_eq!(buffer_path("./bin/my%20model.bin").unwrap(), "bin/my model.bin");
        for bad in ["", "/etc/passwd", "../x.bin", "a/../../x.bin", "http://h/x.bin", "file:///x.bin", "C:\\x.bin", "a%2", "%2e%2e/x.bin"] {
            assert!(buffer_path(bad).is_err(), "{bad}");
        }
        assert_eq!(sibling_key("dir/sub/a.gltf", "a.bin"), "dir/sub/a.bin");
        assert_eq!(sibling_key("a.gltf", "a.bin"), "a.bin");
    }

    #[test]
    fn base64_decodes() {
        assert_eq!(base64_decode("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64_decode("AAEC").unwrap(), vec![0, 1, 2]);
        assert!(base64_decode("a*b").is_err());
    }
}
