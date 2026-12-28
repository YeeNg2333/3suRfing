use super::CipherError;

const TEA_DELTA: u32 = 0x61C8_8647;
const TEA_SUM_END: u32 = 0xC6EF_3720;
const TEA_DEC_KIDX_INIT: u32 = 0x28B7_BD67;

fn load_key_layers(key: &[u8; 48]) -> [[u32; 4]; 3] {
    let mut layers = [[0u32; 4]; 3];
    for (layer, row) in layers.iter_mut().enumerate() {
        for (i, word) in row.iter_mut().enumerate() {
            let off = (layer * 4 + i) * 4;
            *word = u32::from_be_bytes([key[off], key[off + 1], key[off + 2], key[off + 3]]);
        }
    }
    layers
}

fn enc_layer(v0: &mut u32, v1: &mut u32, k: &[u32; 4]) {
    let mut a = *v0;
    let mut b = *v1;
    let mut sum = 0u32;
    loop {
        a = a.wrapping_add(
            (b ^ sum)
                .wrapping_add(k[(sum & 3) as usize])
                .wrapping_add((b << 4) ^ (b >> 5)),
        );
        sum = sum.wrapping_sub(TEA_DELTA);
        b = b.wrapping_add(
            k[((sum >> 11) & 3) as usize]
                .wrapping_add(a ^ sum)
                .wrapping_add((a << 4) ^ (a >> 5)),
        );
        if sum == TEA_SUM_END {
            break;
        }
    }
    *v0 = a;
    *v1 = b;
}

fn dec_layer(v0: &mut u32, v1: &mut u32, k: &[u32; 4]) {
    let mut a = *v0;
    let mut b = *v1;
    let mut sum = TEA_SUM_END;
    let mut kidx = TEA_DEC_KIDX_INIT;
    loop {
        b = b.wrapping_sub(
            (a ^ sum)
                .wrapping_add((a << 4) ^ (a >> 5))
                .wrapping_add(k[((sum >> 11) & 3) as usize]),
        );
        sum = sum.wrapping_add(TEA_DELTA);
        a = a.wrapping_sub(
            k[(kidx & 3) as usize]
                .wrapping_add(b ^ kidx)
                .wrapping_add((b << 4) ^ (b >> 5)),
        );
        kidx = kidx.wrapping_add(TEA_DELTA);
        if sum == 0 {
            break;
        }
    }
    *v0 = a;
    *v1 = b;
}

pub fn encrypt_triple_ecb(key: &[u8; 48], data: &[u8]) -> Vec<u8> {
    let mut total = (data.len() + 7) & !7;
    if total == 0 {
        total = 8;
    }
    let mut buf = vec![0u8; total];
    buf[..data.len()].copy_from_slice(data);

    let k = load_key_layers(key);
    for off in (0..total).step_by(8) {
        let mut v0 = u32::from_be_bytes([buf[off], buf[off + 1], buf[off + 2], buf[off + 3]]);
        let mut v1 = u32::from_be_bytes([buf[off + 4], buf[off + 5], buf[off + 6], buf[off + 7]]);
        enc_layer(&mut v0, &mut v1, &k[0]);
        enc_layer(&mut v0, &mut v1, &k[1]);
        enc_layer(&mut v0, &mut v1, &k[2]);
        buf[off..off + 4].copy_from_slice(&v0.to_be_bytes());
        buf[off + 4..off + 8].copy_from_slice(&v1.to_be_bytes());
    }
    buf
}

pub fn decrypt_triple_ecb(key: &[u8; 48], data: &[u8]) -> Result<Vec<u8>, CipherError> {
    if data.len() < 8 || data.len() % 8 != 0 {
        return Err(CipherError::InvalidCiphertextLength);
    }
    let mut out = data.to_vec();
    let k = load_key_layers(key);
    for off in (0..out.len()).step_by(8) {
        let mut v0 = u32::from_be_bytes([out[off], out[off + 1], out[off + 2], out[off + 3]]);
        let mut v1 = u32::from_be_bytes([out[off + 4], out[off + 5], out[off + 6], out[off + 7]]);
        dec_layer(&mut v0, &mut v1, &k[2]);
        dec_layer(&mut v0, &mut v1, &k[1]);
        dec_layer(&mut v0, &mut v1, &k[0]);
        out[off..off + 4].copy_from_slice(&v0.to_be_bytes());
        out[off + 4..off + 8].copy_from_slice(&v1.to_be_bytes());
    }
    while out.last() == Some(&0) {
        out.pop();
    }
    Ok(out)
}
