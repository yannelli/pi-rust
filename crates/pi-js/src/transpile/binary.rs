//! QuickJS extension cache: one line of metadata, UTF-8 JavaScript, optional source map, and a
//! checksum. The map dominates JSON decoding time. Most line and column numbers fit in two bytes.

use super::{PositionMap, Transpiled};

pub(super) fn encode(key: &str, value: &Transpiled) -> serde_json::Result<Vec<u8>> {
    let metadata = (
        value.format,
        value.free_globals,
        &value.requests,
        &value.cjs_exports,
        value.map.as_ref().map(|_| value.code.len()),
    );
    let mut bytes = serde_json::to_vec(&metadata)?;
    bytes.push(b'\n');
    bytes.extend_from_slice(value.code.as_bytes());
    if let Some(map) = &value.map {
        bytes.reserve(map.tokens.len() * 8);
        for &coordinate in map.tokens.as_flattened() {
            if coordinate < u16::MAX as u32 {
                bytes.extend_from_slice(&(coordinate as u16).to_le_bytes());
            } else {
                bytes.extend_from_slice(&u16::MAX.to_le_bytes());
                bytes.extend_from_slice(&coordinate.to_le_bytes());
            }
        }
    }
    bytes.extend_from_slice(&checksum(key, &bytes).to_le_bytes());
    Ok(bytes)
}

pub(super) fn decode(key: &str, bytes: &[u8]) -> Option<Transpiled> {
    let (body, sum) = bytes.split_last_chunk::<4>()?;
    if checksum(key, body) != u32::from_le_bytes(*sum) {
        return None;
    }
    let mut parts = body.splitn(2, |&byte| byte == b'\n');
    let (format, free_globals, requests, cjs_exports, code_len): (_, _, _, _, Option<usize>) =
        serde_json::from_slice(parts.next()?).ok()?;
    let text = parts.next()?;
    let (code, map) = match code_len {
        None => (text, None),
        Some(len) => {
            let (code, mut data) = text.split_at_checked(len)?;
            let mut tokens = Vec::with_capacity(data.len() / 8);
            while !data.is_empty() {
                let mut token = [0; 4];
                for coordinate in &mut token {
                    let (word, rest) = data.split_first_chunk::<2>()?;
                    data = rest;
                    *coordinate = match u16::from_le_bytes(*word) {
                        u16::MAX => {
                            let (wide, rest) = data.split_first_chunk::<4>()?;
                            data = rest;
                            u32::from_le_bytes(*wide)
                        }
                        n => n.into(),
                    };
                }
                tokens.push(token);
            }
            (code, Some(PositionMap { tokens }))
        }
    };
    let code = std::str::from_utf8(code).ok()?.to_owned();
    Some(Transpiled { code, format, free_globals, map, requests, cjs_exports })
}

fn checksum(key: &str, bytes: &[u8]) -> u32 {
    let mut hash = crc32fast::Hasher::new();
    hash.update(key.as_bytes());
    hash.update(bytes);
    hash.finalize()
}
