use std::fmt::Write;
use std::io::{self, BufReader, Read};

const INITIAL: [u32; 8] = [
    0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
];

const ROUND_CONSTANTS: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub(super) fn hex_digest(bytes: &[u8]) -> String {
    let mut state = INITIAL;
    let chunks = bytes.chunks_exact(64);
    let remainder = chunks.remainder();
    for block in chunks {
        compress(&mut state, block);
    }
    finish_digest(state, remainder, bytes.len() as u64)
}

pub(super) fn hex_digest_reader(reader: impl Read) -> io::Result<String> {
    let mut reader = BufReader::with_capacity(64 * 1024, reader);
    let mut state = INITIAL;
    let mut block = [0; 64];
    let mut used = 0;
    let mut length = 0u64;
    loop {
        match reader.read(&mut block[used..]) {
            Ok(0) => return Ok(finish_digest(state, &block[..used], length)),
            Ok(size) => {
                length += size as u64;
                used += size;
                if used == block.len() {
                    compress(&mut state, &block);
                    used = 0;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    }
}

fn finish_digest(mut state: [u32; 8], remainder: &[u8], length: u64) -> String {
    let mut padding = [0; 128];
    padding[..remainder.len()].copy_from_slice(remainder);
    padding[remainder.len()] = 0x80;
    let end = if remainder.len() < 56 { 64 } else { 128 };
    padding[end - 8..end].copy_from_slice(&length.wrapping_mul(8).to_be_bytes());
    for block in padding[..end].chunks_exact(64) {
        compress(&mut state, block);
    }

    let mut digest = String::with_capacity(64);
    for word in state {
        write!(digest, "{word:08x}").expect("writing to a String cannot fail");
    }
    digest
}

fn compress(state: &mut [u32; 8], block: &[u8]) {
    let mut words = [0u32; 64];
    for (word, bytes) in words.iter_mut().zip(block.chunks_exact(4)) {
        *word = u32::from_be_bytes(bytes.try_into().expect("four-byte word"));
    }
    for index in 16..64 {
        let x = words[index - 15];
        let y = words[index - 2];
        let start = x.rotate_right(7) ^ x.rotate_right(18) ^ (x >> 3);
        let end = y.rotate_right(17) ^ y.rotate_right(19) ^ (y >> 10);
        words[index] = end
            .wrapping_add(words[index - 7])
            .wrapping_add(start)
            .wrapping_add(words[index - 16]);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
    for (word, constant) in words.into_iter().zip(ROUND_CONSTANTS) {
        let sum_e = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
        let choose = (e & f) ^ (!e & g);
        let first = h
            .wrapping_add(sum_e)
            .wrapping_add(choose)
            .wrapping_add(constant)
            .wrapping_add(word);
        let sum_a = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
        let majority = (a & b) ^ (a & c) ^ (b & c);
        let second = sum_a.wrapping_add(majority);

        [a, b, c, d, e, f, g, h] = [
            first.wrapping_add(second),
            a,
            b,
            c,
            d.wrapping_add(first),
            e,
            f,
            g,
        ];
    }
    for (word, round) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *word = word.wrapping_add(round);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_reference_vectors() {
        assert_eq!(
            hex_digest(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        );
        assert_eq!(
            hex_digest(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1",
        );
    }

    #[test]
    fn streaming_digest_matches_byte_digest_across_buffers() {
        let bytes: Vec<_> = (0..150_123).map(|index| (index % 251) as u8).collect();
        assert_eq!(hex_digest_reader(&bytes[..]).unwrap(), hex_digest(&bytes));
    }
}
