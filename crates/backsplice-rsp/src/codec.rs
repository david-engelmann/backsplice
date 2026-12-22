use crate::error::{RspError, RspResult};

pub fn compute_checksum(payload: &[u8]) -> u8 {
    payload.iter().fold(0u8, |acc, &b| acc.wrapping_add(b))
}

pub fn encode_packet(payload: &str) -> String {
    let cksum = compute_checksum(payload.as_bytes());
    format!("${payload}#{cksum:02x}")
}

pub fn decode_packet(frame: &str) -> RspResult<String> {
    let trimmed = frame.trim_start_matches('+');
    let body = trimmed
        .strip_prefix('$')
        .ok_or_else(|| RspError::InvalidPacket("missing leading '$'".to_string()))?;
    let (payload, cksum_str) = body
        .rsplit_once('#')
        .ok_or_else(|| RspError::InvalidPacket("missing '#' checksum delimiter".to_string()))?;
    if cksum_str.len() < 2 {
        return Err(RspError::InvalidPacket("truncated checksum".to_string()));
    }
    let expected = u8::from_str_radix(&cksum_str[..2], 16)
        .map_err(|_| RspError::InvalidPacket(format!("invalid checksum hex '{}'", cksum_str)))?;
    let actual = compute_checksum(payload.as_bytes());
    if expected != actual {
        return Err(RspError::ChecksumMismatch { expected, actual });
    }
    unescape_and_expand(payload)
}

pub fn escape_bytes(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for &b in data {
        if matches!(b, b'#' | b'$' | b'}' | b'*') {
            out.push(b'}');
            out.push(b ^ 0x20);
        } else {
            out.push(b);
        }
    }
    out
}

pub fn unescape_and_expand(payload: &str) -> RspResult<String> {
    let bytes = payload.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'}' => {
                i += 1;
                if i >= bytes.len() {
                    return Err(RspError::InvalidPacket(
                        "dangling '}' escape byte".to_string(),
                    ));
                }
                out.push(bytes[i] ^ 0x20);
            }
            b'*' => {
                if out.is_empty() || i + 1 >= bytes.len() {
                    return Err(RspError::InvalidPacket(
                        "malformed RLE sequence".to_string(),
                    ));
                }
                i += 1;
                let count = bytes[i].checked_sub(29).ok_or_else(|| {
                    RspError::InvalidPacket("invalid RLE repeat byte".to_string())
                })?;
                let prev = *out.last().unwrap();
                for _ in 0..count {
                    out.push(prev);
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

pub fn encode_qcmd(cmd: &str) -> String {
    format!("qRcmd,{}", hex::encode(cmd.as_bytes()))
}

pub fn decode_qcmd_hex_output(reply: &str) -> RspResult<String> {
    let body = reply.strip_prefix('O').unwrap_or(reply);
    if body == "OK" || body.is_empty() {
        return Ok(String::new());
    }
    let bytes = hex::decode(body.trim())
        .map_err(|e| RspError::InvalidPacket(format!("invalid qRcmd hex reply: {e}")))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

pub fn parse_rr_when_event(text: &str) -> RspResult<u64> {
    // rr emits: "Current event: 42\n" or raw digits.
    let cleaned = text.trim();
    if let Some(rest) = cleaned.strip_prefix("Current event:") {
        let token = rest
            .split_whitespace()
            .next()
            .ok_or_else(|| RspError::InvalidPacket("empty event in qRcmd when".to_string()))?;
        return token
            .parse::<u64>()
            .map_err(|e| RspError::InvalidPacket(format!("bad rr event '{token}': {e}")));
    }
    for word in cleaned.split_whitespace() {
        if let Ok(v) = word.parse::<u64>() {
            return Ok(v);
        }
    }
    Err(RspError::InvalidPacket(format!(
        "could not parse rr event from '{cleaned}'"
    )))
}

pub fn parse_rr_when_ticks(text: &str) -> RspResult<u64> {
    // rr emits: "Current tick: 12345\n" or "Current ticks: 12345\n" or raw digits.
    let cleaned = text.trim();
    for prefix in ["Current tick:", "Current ticks:", "Ticks:"] {
        if let Some(rest) = cleaned.strip_prefix(prefix) {
            let token = rest.split_whitespace().next().ok_or_else(|| {
                RspError::InvalidPacket("empty ticks in qRcmd when-ticks".to_string())
            })?;
            return token
                .parse::<u64>()
                .map_err(|e| RspError::InvalidPacket(format!("bad rr ticks '{token}': {e}")));
        }
    }
    for word in cleaned.split_whitespace() {
        if let Ok(v) = word.parse::<u64>() {
            return Ok(v);
        }
    }
    Err(RspError::InvalidPacket(format!(
        "could not parse rr ticks from '{cleaned}'"
    )))
}

pub fn format_z2_set(addr: u64, len: u32) -> String {
    format!("Z2,{addr:x},{len:x}")
}

pub fn format_z2_clear(addr: u64, len: u32) -> String {
    format!("z2,{addr:x},{len:x}")
}

pub fn parse_thread_id(val: &str) -> Option<u32> {
    // Format: "p<pid>.<tid>" or "<tid>" in hex.
    let tid_hex = match val.split_once('.') {
        Some((_, tid)) => tid,
        None => val.strip_prefix('p').unwrap_or(val),
    };
    u32::from_str_radix(tid_hex, 16).ok()
}

pub fn parse_stop_reply_watch_addr(reply: &str) -> Option<(String, u64)> {
    let body = reply.strip_prefix('T')?;
    if body.len() < 2 {
        return None;
    }
    for pair in body[2..].split(';') {
        if pair.is_empty() {
            continue;
        }
        if let Some((k, v)) = pair.split_once(':')
            && matches!(k, "watch" | "rwatch" | "awatch")
            && let Ok(addr) = u64::from_str_radix(v, 16)
        {
            return Some((k.to_string(), addr));
        }
    }
    None
}

pub fn parse_stop_reply_thread(reply: &str) -> Option<u32> {
    let body = reply.strip_prefix('T')?;
    if body.len() < 2 {
        return None;
    }
    for pair in body[2..].split(';') {
        if let Some((k, v)) = pair.split_once(':')
            && k == "thread"
        {
            return parse_thread_id(v);
        }
    }
    None
}
