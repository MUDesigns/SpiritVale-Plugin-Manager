//! Wire readers matching SpiritVale.Overlay.Capture FishNet WireReader.

#[derive(Debug, Clone, Copy)]
pub struct PackedInt {
    pub value: i32,
    pub next: usize,
}

fn read_packed_u64(buf: &[u8], start: usize) -> Option<(u64, usize)> {
    let mut value: u64 = 0;
    let mut shift = 0;
    let mut offset = start;
    while offset < buf.len() && offset - start < 10 {
        let b = buf[offset];
        offset += 1;
        value |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some((value, offset));
        }
        shift += 7;
    }
    None
}

pub fn read_signed_packed(buf: &[u8], start: usize) -> Option<PackedInt> {
    let (u, next) = read_packed_u64(buf, start)?;
    let signed = ((u >> 1) as i64) ^ -((u & 1) as i64);
    if signed < i32::MIN as i64 || signed > i32::MAX as i64 {
        return None;
    }
    Some(PackedInt {
        value: signed as i32,
        next,
    })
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

#[allow(dead_code)]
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

#[allow(dead_code)]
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

pub fn read_u16_at(buf: &[u8], start: usize) -> Option<u16> {
    if start + 2 > buf.len() {
        return None;
    }
    Some(u16::from_le_bytes([buf[start], buf[start + 1]]))
}

pub fn read_i32_at(buf: &[u8], start: usize) -> Option<i32> {
    if start + 4 > buf.len() {
        return None;
    }
    Some(i32::from_le_bytes([
        buf[start],
        buf[start + 1],
        buf[start + 2],
        buf[start + 3],
    ]))
}

pub fn checked_end(buf: &[u8], start: usize, length: i32) -> Option<usize> {
    if length < 0 {
        return None;
    }
    let end = start.checked_add(length as usize)?;
    if end > buf.len() {
        return None;
    }
    Some(end)
}

#[derive(Debug, Clone, Copy)]
pub struct NetworkObjectRef {
    pub object_id: i32,
    pub spawned: bool,
    pub next: usize,
}

pub fn read_network_object_ref(buf: &[u8], start: usize) -> Option<NetworkObjectRef> {
    let obj = read_signed_packed(buf, start)?;
    if obj.value == -1 {
        return Some(NetworkObjectRef {
            object_id: obj.value,
            spawned: false,
            next: obj.next,
        });
    }
    if obj.next >= buf.len() {
        return None;
    }
    let flag = buf[obj.next];
    if flag > 1 {
        return None;
    }
    Some(NetworkObjectRef {
        object_id: obj.value,
        spawned: flag == 1,
        next: obj.next + 1,
    })
}

#[derive(Debug, Clone, Copy)]
pub struct NetworkBehaviourHeader {
    pub object_id: i32,
    pub component_index: u8,
    pub next: usize,
}

pub fn read_network_behaviour_header(buf: &[u8], start: usize) -> Option<NetworkBehaviourHeader> {
    let reference = read_network_object_ref(buf, start)?;
    if !reference.spawned {
        return None;
    }
    if reference.next >= buf.len() {
        return None;
    }
    Some(NetworkBehaviourHeader {
        object_id: reference.object_id,
        component_index: buf[reference.next],
        next: reference.next + 1,
    })
}

pub fn has_control_chars(value: &str) -> bool {
    value.chars().any(|c| c < '\u{20}' || c == '\u{7f}')
}
