//! Wire readers matching SpiritVale.Overlay.Capture FishNet WireReader.

#[derive(Debug, Clone, Copy)]
pub struct PackedInt {
    pub value: i32,
    pub next: usize,
}

pub fn read_unsigned_packed(buf: &[u8], start: usize) -> Option<PackedInt> {
    let mut value: u64 = 0;
    let mut shift = 0;
    let mut offset = start;
    while offset < buf.len() && offset - start < 10 {
        let b = buf[offset];
        offset += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            if value > i32::MAX as u64 {
                return None;
            }
            return Some(PackedInt {
                value: value as i32,
                next: offset,
            });
        }
        shift += 7;
    }
    None
}

pub fn read_signed_packed(buf: &[u8], start: usize) -> Option<PackedInt> {
    let mut u: u64 = 0;
    let mut shift = 0;
    let mut offset = start;
    while offset < buf.len() && offset - start < 10 {
        let b = buf[offset];
        offset += 1;
        u |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            let signed = ((u >> 1) as i64) ^ -((u & 1) as i64);
            if signed < i32::MIN as i64 || signed > i32::MAX as i64 {
                return None;
            }
            return Some(PackedInt {
                value: signed as i32,
                next: offset,
            });
        }
        shift += 7;
    }
    None
}

pub fn read_bool(buf: &[u8], offset: &mut usize) -> Option<bool> {
    if *offset >= buf.len() {
        return None;
    }
    let b = buf[*offset];
    *offset += 1;
    match b {
        0 => Some(false),
        1 => Some(true),
        _ => None,
    }
}

pub fn read_string_utf8_packed(buf: &[u8], offset: &mut usize) -> Option<Option<String>> {
    let len = read_signed_packed(buf, *offset)?;
    *offset = len.next;
    if len.value == -1 {
        return Some(None);
    }
    if len.value < 0 {
        return None;
    }
    let n = len.value as usize;
    if *offset + n > buf.len() {
        return None;
    }
    let s = String::from_utf8_lossy(&buf[*offset..*offset + n]).into_owned();
    *offset += n;
    Some(Some(s))
}

pub fn read_u16_le(buf: &[u8], offset: &mut usize) -> Option<u16> {
    if *offset + 2 > buf.len() {
        return None;
    }
    let v = u16::from_le_bytes([buf[*offset], buf[*offset + 1]]);
    *offset += 2;
    Some(v)
}

pub fn read_u32_le(buf: &[u8], offset: &mut usize) -> Option<u32> {
    if *offset + 4 > buf.len() {
        return None;
    }
    let v = u32::from_le_bytes([
        buf[*offset],
        buf[*offset + 1],
        buf[*offset + 2],
        buf[*offset + 3],
    ]);
    *offset += 4;
    Some(v)
}

pub fn read_i32_le(buf: &[u8], offset: &mut usize) -> Option<i32> {
    read_u32_le(buf, offset).map(|u| u as i32)
}

pub fn read_f32_le(buf: &[u8], offset: &mut usize) -> Option<f32> {
    if *offset + 4 > buf.len() {
        return None;
    }
    let v = f32::from_le_bytes([
        buf[*offset],
        buf[*offset + 1],
        buf[*offset + 2],
        buf[*offset + 3],
    ]);
    *offset += 4;
    Some(v)
}
