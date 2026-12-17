//! A zip archive without compression in which the data of every file starts on a
//! 64 byte boundary, as a `.usdz` package wants.

const ALIGNMENT: usize = 64;
// The version that reading a stored file needs.
const VERSION: u16 = 10;
// The 1st of January 1980, the first date of the format, so that the same tree
// writes the same bytes.
const DATE: u16 = 0x0021;
// The identifier of the extra field that only pads, as the USD library writes it.
const PADDING_ID: u16 = 0x1986;

fn crc32(data: &[u8]) -> u32 {
    let table: [u32; 256] = std::array::from_fn(|i| {
        (0..8).fold(i as u32, |crc, _| {
            (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1))
        })
    });
    !data.iter().fold(u32::MAX, |crc, &byte| {
        (crc >> 8) ^ table[usize::from(crc as u8 ^ byte)]
    })
}

fn put16(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}

fn put32(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

/// The archive of `files`, each a name and its bytes, in this order.
pub fn archive(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let size = data.len() as u32;
        // Pads the header with an extra field, which takes 4 bytes at least.
        let start = out.len() + 30 + name.len();
        let mut padding = start.next_multiple_of(ALIGNMENT) - start;
        if padding > 0 && padding < 4 {
            padding += ALIGNMENT;
        }
        put32(&mut out, 0x0403_4B50);
        for value in [VERSION, 0, 0, 0, DATE] {
            put16(&mut out, value);
        }
        for value in [crc, size, size] {
            put32(&mut out, value);
        }
        put16(&mut out, name.len() as u16);
        put16(&mut out, padding as u16);
        out.extend(name.as_bytes());
        if padding > 0 {
            put16(&mut out, PADDING_ID);
            put16(&mut out, padding as u16 - 4);
            out.resize(out.len() + padding - 4, 0);
        }
        out.extend(data);

        put32(&mut directory, 0x0201_4B50);
        for value in [VERSION, VERSION, 0, 0, 0, DATE] {
            put16(&mut directory, value);
        }
        for value in [crc, size, size] {
            put32(&mut directory, value);
        }
        for value in [name.len() as u16, 0, 0, 0, 0] {
            put16(&mut directory, value);
        }
        put32(&mut directory, 0);
        put32(&mut directory, offset);
        directory.extend(name.as_bytes());
    }
    let (start, size) = (out.len() as u32, directory.len() as u32);
    out.append(&mut directory);
    put32(&mut out, 0x0605_4B50);
    for value in [0, 0, files.len() as u16, files.len() as u16] {
        put16(&mut out, value);
    }
    put32(&mut out, size);
    put32(&mut out, start);
    put16(&mut out, 0);
    out
}
