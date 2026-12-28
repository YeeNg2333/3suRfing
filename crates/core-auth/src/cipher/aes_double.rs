use super::CipherError;

const AES_S: [u8; 256] = [
    0x63, 0x7c, 0x77, 0x7b, 0xf2, 0x6b, 0x6f, 0xc5, 0x30, 0x01, 0x67, 0x2b, 0xfe, 0xd7, 0xab, 0x76,
    0xca, 0x82, 0xc9, 0x7d, 0xfa, 0x59, 0x47, 0xf0, 0xad, 0xd4, 0xa2, 0xaf, 0x9c, 0xa4, 0x72, 0xc0,
    0xb7, 0xfd, 0x93, 0x26, 0x36, 0x3f, 0xf7, 0xcc, 0x34, 0xa5, 0xe5, 0xf1, 0x71, 0xd8, 0x31, 0x15,
    0x04, 0xc7, 0x23, 0xc3, 0x18, 0x96, 0x05, 0x9a, 0x07, 0x12, 0x80, 0xe2, 0xeb, 0x27, 0xb2, 0x75,
    0x09, 0x83, 0x2c, 0x1a, 0x1b, 0x6e, 0x5a, 0xa0, 0x52, 0x3b, 0xd6, 0xb3, 0x29, 0xe3, 0x2f, 0x84,
    0x53, 0xd1, 0x00, 0xed, 0x20, 0xfc, 0xb1, 0x5b, 0x6a, 0xcb, 0xbe, 0x39, 0x4a, 0x4c, 0x58, 0xcf,
    0xd0, 0xef, 0xaa, 0xfb, 0x43, 0x4d, 0x33, 0x85, 0x45, 0xf9, 0x02, 0x7f, 0x50, 0x3c, 0x9f, 0xa8,
    0x51, 0xa3, 0x40, 0x8f, 0x92, 0x9d, 0x38, 0xf5, 0xbc, 0xb6, 0xda, 0x21, 0x10, 0xff, 0xf3, 0xd2,
    0xcd, 0x0c, 0x13, 0xec, 0x5f, 0x97, 0x44, 0x17, 0xc4, 0xa7, 0x7e, 0x3d, 0x64, 0x5d, 0x19, 0x73,
    0x60, 0x81, 0x4f, 0xdc, 0x22, 0x2a, 0x90, 0x88, 0x46, 0xee, 0xb8, 0x14, 0xde, 0x5e, 0x0b, 0xdb,
    0xe0, 0x32, 0x3a, 0x0a, 0x49, 0x06, 0x24, 0x5c, 0xc2, 0xd3, 0xac, 0x62, 0x91, 0x95, 0xe4, 0x79,
    0xe7, 0xc8, 0x37, 0x6d, 0x8d, 0xd5, 0x4e, 0xa9, 0x6c, 0x56, 0xf4, 0xea, 0x65, 0x7a, 0xae, 0x08,
    0xba, 0x78, 0x25, 0x2e, 0x1c, 0xa6, 0xb4, 0xc6, 0xe8, 0xdd, 0x74, 0x1f, 0x4b, 0xbd, 0x8b, 0x8a,
    0x70, 0x3e, 0xb5, 0x66, 0x48, 0x03, 0xf6, 0x0e, 0x61, 0x35, 0x57, 0xb9, 0x86, 0xc1, 0x1d, 0x9e,
    0xe1, 0xf8, 0x98, 0x11, 0x69, 0xd9, 0x8e, 0x94, 0x9b, 0x1e, 0x87, 0xe9, 0xce, 0x55, 0x28, 0xdf,
    0x8c, 0xa1, 0x89, 0x0d, 0xbf, 0xe6, 0x42, 0x68, 0x41, 0x99, 0x2d, 0x0f, 0xb0, 0x54, 0xbb, 0x16,
];

const AES_INV_S: [u8; 256] = [
    0x52, 0x09, 0x6a, 0xd5, 0x30, 0x36, 0xa5, 0x38, 0xbf, 0x40, 0xa3, 0x9e, 0x81, 0xf3, 0xd7, 0xfb,
    0x7c, 0xe3, 0x39, 0x82, 0x9b, 0x2f, 0xff, 0x87, 0x34, 0x8e, 0x43, 0x44, 0xc4, 0xde, 0xe9, 0xcb,
    0x54, 0x7b, 0x94, 0x32, 0xa6, 0xc2, 0x23, 0x3d, 0xee, 0x4c, 0x95, 0x0b, 0x42, 0xfa, 0xc3, 0x4e,
    0x08, 0x2e, 0xa1, 0x66, 0x28, 0xd9, 0x24, 0xb2, 0x76, 0x5b, 0xa2, 0x49, 0x6d, 0x8b, 0xd1, 0x25,
    0x72, 0xf8, 0xf6, 0x64, 0x86, 0x68, 0x98, 0x16, 0xd4, 0xa4, 0x5c, 0xcc, 0x5d, 0x65, 0xb6, 0x92,
    0x6c, 0x70, 0x48, 0x50, 0xfd, 0xed, 0xb9, 0xda, 0x5e, 0x15, 0x46, 0x57, 0xa7, 0x8d, 0x9d, 0x84,
    0x90, 0xd8, 0xab, 0x00, 0x8c, 0xbc, 0xd3, 0x0a, 0xf7, 0xe4, 0x58, 0x05, 0xb8, 0xb3, 0x45, 0x06,
    0xd0, 0x2c, 0x1e, 0x8f, 0xca, 0x3f, 0x0f, 0x02, 0xc1, 0xaf, 0xbd, 0x03, 0x01, 0x13, 0x8a, 0x6b,
    0x3a, 0x91, 0x11, 0x41, 0x4f, 0x67, 0xdc, 0xea, 0x97, 0xf2, 0xcf, 0xce, 0xf0, 0xb4, 0xe6, 0x73,
    0x96, 0xac, 0x74, 0x22, 0xe7, 0xad, 0x35, 0x85, 0xe2, 0xf9, 0x37, 0xe8, 0x1c, 0x75, 0xdf, 0x6e,
    0x47, 0xf1, 0x1a, 0x71, 0x1d, 0x29, 0xc5, 0x89, 0x6f, 0xb7, 0x62, 0x0e, 0xaa, 0x18, 0xbe, 0x1b,
    0xfc, 0x56, 0x3e, 0x4b, 0xc6, 0xd2, 0x79, 0x20, 0x9a, 0xdb, 0xc0, 0xfe, 0x78, 0xcd, 0x5a, 0xf4,
    0x1f, 0xdd, 0xa8, 0x33, 0x88, 0x07, 0xc7, 0x31, 0xb1, 0x12, 0x10, 0x59, 0x27, 0x80, 0xec, 0x5f,
    0x60, 0x51, 0x7f, 0xa9, 0x19, 0xb5, 0x4a, 0x0d, 0x2d, 0xe5, 0x7a, 0x9f, 0x93, 0xc9, 0x9c, 0xef,
    0xa0, 0xe0, 0x3b, 0x4d, 0xae, 0x2a, 0xf5, 0xb0, 0xc8, 0xeb, 0xbb, 0x3c, 0x83, 0x53, 0x99, 0x61,
    0x17, 0x2b, 0x04, 0x7e, 0xba, 0x77, 0xd6, 0x26, 0xe1, 0x69, 0x14, 0x63, 0x55, 0x21, 0x0c, 0x7d,
];

const AES_RC: [u8; 10] = [0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1b, 0x36];

#[inline]
fn xtime(x: u8) -> u8 {
    (x << 1) ^ if x & 0x80 != 0 { 0x1b } else { 0 }
}

#[inline]
fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1b;
        }
        b >>= 1;
    }
    p
}

/// Custom transposed key expansion matching ESurfingClient-CVersion `aes_double_key_expand`.
fn key_expand(key: &[u8; 16]) -> [u8; 176] {
    let mut sk = [0u8; 176];
    sk[0] = key[0];
    sk[1] = key[4];
    sk[2] = key[8];
    sk[3] = key[12];
    sk[4] = key[1];
    sk[5] = key[5];
    sk[6] = key[9];
    sk[7] = key[13];
    sk[8] = key[2];
    sk[9] = key[6];
    sk[10] = key[10];
    sk[11] = key[14];
    sk[12] = key[3];
    sk[13] = key[7];
    sk[14] = key[11];
    sk[15] = key[15];

    for (round, &rc) in AES_RC.iter().enumerate() {
        let base = 15 + round * 16;
        let v4 = AES_S[sk[base - 8] as usize] ^ rc;
        let v5 = AES_S[sk[base - 4] as usize] ^ sk[base - 11];
        let v6 = sk[base - 15];
        let v7 = AES_S[sk[base - 12] as usize] ^ sk[base - 3];
        let v8 = sk[base - 10];
        let v9 = AES_S[sk[base] as usize];
        sk[base + 5] = v5;
        let v10 = sk[base - 7];
        let v11 = v5 ^ v8;
        let v12 = sk[base - 2];
        let v13 = v4 ^ v6;
        let v14 = sk[base - 6];
        sk[base + 13] = v7;
        let v15 = v7 ^ v12;
        let v16 = sk[base - 9];
        let v17 = v9 ^ v10;
        sk[base + 9] = v17;
        let v18 = v17 ^ v14;
        let v19 = sk[base - 14];
        sk[base + 6] = v11;
        let v20 = v11 ^ v16;
        let v21 = sk[base - 1];
        sk[base + 1] = v13;
        let v22 = v13 ^ v19;
        let v23 = sk[base - 5];
        sk[base + 14] = v15;
        let v24 = v15 ^ v21;
        let v25 = sk[base - 8];
        sk[base + 10] = v18;
        let v26 = v18 ^ v23;
        let v27 = sk[base - 13];
        sk[base + 7] = v20;
        let v28 = v20 ^ v25;
        let v29 = sk[base];
        sk[base + 2] = v22;
        let v30 = v22 ^ v27;
        let v31 = sk[base - 4];
        sk[base + 15] = v24;
        let v32 = v24 ^ v29;
        let v33 = sk[base - 12];
        sk[base + 11] = v26;
        sk[base + 3] = v30;
        sk[base + 8] = v28;
        sk[base + 12] = v26 ^ v31;
        sk[base + 4] = v30 ^ v33;
        sk[base + 16] = v32;
    }

    sk
}

fn block_encrypt(sk: &[u8; 176], input: &[u8; 16]) -> [u8; 16] {
    let mut s = [0u8; 16];
    for r in 0..4 {
        for c in 0..4 {
            s[r * 4 + c] = input[c * 4 + r] ^ sk[r * 4 + c];
        }
    }

    for rnd in 1..=10 {
        for b in &mut s {
            *b = AES_S[*b as usize];
        }
        let mut t = [0u8; 16];
        for r in 0..4 {
            for c in 0..4 {
                t[r * 4 + c] = s[r * 4 + ((c + r) & 3)];
            }
        }
        s = t;
        if rnd < 10 {
            for c in 0..4 {
                let a0 = s[c];
                let a1 = s[4 + c];
                let a2 = s[8 + c];
                let a3 = s[12 + c];
                s[c] = xtime(a0) ^ (xtime(a1) ^ a1) ^ a2 ^ a3;
                s[4 + c] = a0 ^ xtime(a1) ^ (xtime(a2) ^ a2) ^ a3;
                s[8 + c] = a0 ^ a1 ^ xtime(a2) ^ (xtime(a3) ^ a3);
                s[12 + c] = (xtime(a0) ^ a0) ^ a1 ^ a2 ^ xtime(a3);
            }
        }
        for i in 0..16 {
            s[i] ^= sk[16 * rnd + i];
        }
    }

    let mut out = [0u8; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[c * 4 + r] = s[r * 4 + c];
        }
    }
    out
}

fn block_decrypt(sk: &[u8; 176], input: &[u8; 16]) -> [u8; 16] {
    let mut s = [0u8; 16];
    for r in 0..4 {
        for c in 0..4 {
            s[r * 4 + c] = input[c * 4 + r] ^ sk[160 + r * 4 + c];
        }
    }

    for rnd in (1..=9).rev() {
        let mut t = [0u8; 16];
        for r in 0..4 {
            for c in 0..4 {
                t[r * 4 + c] = s[r * 4 + ((c + 4 - r) & 3)];
            }
        }
        for i in 0..16 {
            s[i] = AES_INV_S[t[i] as usize] ^ sk[16 * rnd + i];
        }
        for c in 0..4 {
            let a0 = s[c];
            let a1 = s[4 + c];
            let a2 = s[8 + c];
            let a3 = s[12 + c];
            s[c] = gf_mul(0x0e, a0) ^ gf_mul(0x0b, a1) ^ gf_mul(0x0d, a2) ^ gf_mul(0x09, a3);
            s[4 + c] = gf_mul(0x09, a0) ^ gf_mul(0x0e, a1) ^ gf_mul(0x0b, a2) ^ gf_mul(0x0d, a3);
            s[8 + c] = gf_mul(0x0d, a0) ^ gf_mul(0x09, a1) ^ gf_mul(0x0e, a2) ^ gf_mul(0x0b, a3);
            s[12 + c] = gf_mul(0x0b, a0) ^ gf_mul(0x0d, a1) ^ gf_mul(0x09, a2) ^ gf_mul(0x0e, a3);
        }
    }

    let mut t = [0u8; 16];
    for r in 0..4 {
        for c in 0..4 {
            t[r * 4 + c] = s[r * 4 + ((c + 4 - r) & 3)];
        }
    }
    for i in 0..16 {
        s[i] = AES_INV_S[t[i] as usize] ^ sk[i];
    }

    let mut out = [0u8; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[c * 4 + r] = s[r * 4 + c];
        }
    }
    out
}

fn cbc_layer_encrypt(key: &[u8; 16], iv: &[u8; 16], data: &[u8]) -> Vec<u8> {
    let mut total = (data.len() + 15) & !15;
    if total == 0 {
        total = 16;
    }
    let mut buf = vec![0u8; 16 + total];
    buf[..16].copy_from_slice(iv);
    buf[16..16 + data.len()].copy_from_slice(data);

    let sk = key_expand(key);
    let mut prev = *iv;
    for off in (0..total).step_by(16) {
        let mut block = [0u8; 16];
        for i in 0..16 {
            block[i] = buf[16 + off + i] ^ prev[i];
        }
        let enc = block_encrypt(&sk, &block);
        buf[16 + off..16 + off + 16].copy_from_slice(&enc);
        prev = enc;
    }
    buf
}

fn cbc_layer_decrypt(key: &[u8; 16], data: &[u8]) -> Result<Vec<u8>, CipherError> {
    if data.len() < 32 || data.len() % 16 != 0 {
        return Err(CipherError::InvalidCiphertextLength);
    }
    let total = data.len() - 16;
    let mut out = vec![0u8; total];
    let sk = key_expand(key);
    let mut prev: [u8; 16] = data[..16].try_into().expect("slice len is 16");

    for off in (0..total).step_by(16) {
        let ct_block: [u8; 16] = data[16 + off..16 + off + 16]
            .try_into()
            .expect("slice len is 16");
        let dec = block_decrypt(&sk, &ct_block);
        for i in 0..16 {
            out[off + i] = dec[i] ^ prev[i];
        }
        prev = ct_block;
    }
    Ok(out)
}

fn ecb_layer_encrypt(key: &[u8; 16], data: &[u8]) -> Vec<u8> {
    let mut total = (data.len() + 15) & !15;
    if total == 0 {
        total = 16;
    }
    let mut buf = vec![0u8; total];
    buf[..data.len()].copy_from_slice(data);

    let sk = key_expand(key);
    for off in (0..total).step_by(16) {
        let block: [u8; 16] = buf[off..off + 16].try_into().expect("slice len is 16");
        let enc = block_encrypt(&sk, &block);
        buf[off..off + 16].copy_from_slice(&enc);
    }
    buf
}

fn ecb_layer_decrypt(key: &[u8; 16], data: &[u8]) -> Result<Vec<u8>, CipherError> {
    if data.len() < 16 || data.len() % 16 != 0 {
        return Err(CipherError::InvalidCiphertextLength);
    }
    let mut out = vec![0u8; data.len()];
    let sk = key_expand(key);
    for off in (0..data.len()).step_by(16) {
        let block: [u8; 16] = data[off..off + 16].try_into().expect("slice len is 16");
        let dec = block_decrypt(&sk, &block);
        out[off..off + 16].copy_from_slice(&dec);
    }
    Ok(out)
}

pub fn encrypt_double_cbc(key: &[u8; 32], iv: &[u8; 16], data: &[u8]) -> Vec<u8> {
    let k1: &[u8; 16] = key[..16].try_into().expect("key len 32");
    let k2: &[u8; 16] = key[16..32].try_into().expect("key len 32");
    let m1 = cbc_layer_encrypt(k1, iv, data);
    cbc_layer_encrypt(k2, iv, &m1)
}

pub fn decrypt_double_cbc(key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>, CipherError> {
    let k1: &[u8; 16] = key[..16].try_into().expect("key len 32");
    let k2: &[u8; 16] = key[16..32].try_into().expect("key len 32");
    let m1 = cbc_layer_decrypt(k2, data)?;
    let mut pt = cbc_layer_decrypt(k1, &m1)?;
    while pt.last() == Some(&0) {
        pt.pop();
    }
    Ok(pt)
}

pub fn encrypt_double_ecb(key: &[u8; 32], data: &[u8]) -> Vec<u8> {
    let k1: &[u8; 16] = key[..16].try_into().expect("key len 32");
    let k2: &[u8; 16] = key[16..32].try_into().expect("key len 32");
    let m1 = ecb_layer_encrypt(k1, data);
    ecb_layer_encrypt(k2, &m1)
}

pub fn decrypt_double_ecb(key: &[u8; 32], data: &[u8]) -> Result<Vec<u8>, CipherError> {
    let k1: &[u8; 16] = key[..16].try_into().expect("key len 32");
    let k2: &[u8; 16] = key[16..32].try_into().expect("key len 32");
    let m1 = ecb_layer_decrypt(k2, data)?;
    let mut pt = ecb_layer_decrypt(k1, &m1)?;
    while pt.last() == Some(&0) {
        pt.pop();
    }
    Ok(pt)
}
