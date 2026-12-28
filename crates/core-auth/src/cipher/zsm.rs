use super::CipherError;

fn is_uuid_bytes(data: &[u8]) -> bool {
    if data.len() != 36 {
        return false;
    }
    for (i, &b) in data.iter().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            if b != b'-' {
                return false;
            }
        } else if !b.is_ascii_hexdigit() {
            return false;
        }
    }
    true
}

fn read_pascal_string<'a>(data: &'a [u8], offset: &mut usize) -> Option<&'a [u8]> {
    let len = *data.get(*offset)? as usize;
    *offset += 1;
    let end = offset.checked_add(len)?;
    let slice = data.get(*offset..end)?;
    *offset = end;
    Some(slice)
}

fn uuid_bytes_to_upper(data: &[u8]) -> String {
    let mut s = String::with_capacity(36);
    for &b in data {
        s.push((b as char).to_ascii_uppercase());
    }
    s
}

/// Extract the uppercase 36-character UUID `Algo-ID` from a binary ZSM packet.
pub fn extract_algo_id_from_zsm(zsm: &[u8]) -> Result<String, CipherError> {
    if zsm.len() < 5 {
        return Err(CipherError::InvalidZsm);
    }

    let mut offset = 3usize;
    if let (Some(str1), Some(str2)) = (
        read_pascal_string(zsm, &mut offset),
        read_pascal_string(zsm, &mut offset),
    ) {
        if is_uuid_bytes(str2) {
            return Ok(uuid_bytes_to_upper(str2));
        }
        if is_uuid_bytes(str1) {
            return Ok(uuid_bytes_to_upper(str1));
        }
    }

    let mut end = zsm.len();
    while end > 0 && matches!(zsm[end - 1], b'\n' | b'\r' | b'\0' | b' ' | b'\t') {
        end -= 1;
    }
    if end >= 36 && is_uuid_bytes(&zsm[end - 36..end]) {
        return Ok(uuid_bytes_to_upper(&zsm[end - 36..end]));
    }

    Err(CipherError::InvalidZsm)
}
