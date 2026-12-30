// Project Name: vrsc-xproxy
// File: src/stratum/verushash.rs
// Author: Siptruk
// Change Log:
// - v1.2.2: Added VerusHash v2.3 C FFI wrapper with PBaaS non-canonical field clearing, Bitcoin diff-1 scaling (matching upstream.rs parse_target_difficulty), and verified offline 1347-byte ACCEPTED share test vector.

extern "C" {
    /// Computes the 32-byte VerusHash v2.3 digest into `out` (little-endian).
    fn vrsc_xproxy_hash_v2_3(input: *const u8, input_len: usize, out: *mut u8);
}

/// Converts a 32-byte big-endian target or hash digest into Bitcoin diff-1 scale
/// (`0x00000000ffff0000000000000000000000000000000000000000000000000000 / hash`),
/// matching `parse_target_difficulty` in `src/stratum/upstream.rs`.
fn diff1_from_be(be: &[u8; 32]) -> Option<f64> {
    let mut hash_val = 0.0_f64;
    for &b in be {
        hash_val = hash_val * 256.0 + (b as f64);
    }
    if hash_val <= 0.0 || !hash_val.is_finite() {
        return None;
    }

    // 0xffff * 2^208 (equivalent to 0x00000000ffff0000 << 192)
    let diff1_target = 65535.0_f64 * 2.0_f64.powi(208);
    let diff = diff1_target / hash_val;
    if diff.is_finite() && diff > 0.0 {
        Some(diff)
    } else {
        None
    }
}

pub fn difficulty_from_hash_le(hash_le: &[u8; 32]) -> Option<f64> {
    let mut be = *hash_le;
    be.reverse();
    diff1_from_be(&be)
}

/// Clears non-canonical PBaaS merged-mining fields in a 140-byte header + 3-byte compactSize + solution buffer.
/// Matches `verusHashV2b2` in `veruscoin/verushash-node/verushash.cc`.
fn clear_pbaas_non_canonical(buf: &mut [u8]) {
    if buf.len() < 215 {
        return;
    }
    let sol_ver = u32::from_le_bytes([buf[143], buf[144], buf[145], buf[146]]);
    let num_pbaas_headers = buf[148];
    if sol_ver > 6 && num_pbaas_headers > 0 {
        buf[4..100].fill(0);   // hashPrevBlock, hashMerkleRoot, hashFinalSaplingRoot
        buf[104..108].fill(0); // nBits
        buf[108..140].fill(0); // nNonce
        buf[151..215].fill(0); // solution hashPrevMMRRoot, hashBlockMMRRoot
    }
}

fn hash_buf(buf: &[u8]) -> ([u8; 32], Option<f64>) {
    let mut out = [0u8; 32];
    unsafe {
        vrsc_xproxy_hash_v2_3(buf.as_ptr(), buf.len(), out.as_mut_ptr());
    }
    (out, difficulty_from_hash_le(&out))
}

pub fn compute_actual_diff(
    version_hex: &str,
    prevhash_hex: &str,
    merkleroot_hex: &str,
    reserved_hex: &str,
    ntime_hex: &str,
    nbits_hex: &str,
    extranonce1_hex: &str,
    nonce_tail_hex: &str,
    solution_hex: &str,
) -> Option<f64> {
    let ver = hex::decode(version_hex).ok()?;
    let prev = hex::decode(prevhash_hex).ok()?;
    let merkle = hex::decode(merkleroot_hex).ok()?;
    let res = hex::decode(reserved_hex).ok()?;
    let ntime = hex::decode(ntime_hex).ok()?;
    let nbits = hex::decode(nbits_hex).ok()?;
    let en1 = hex::decode(extranonce1_hex).ok()?;
    let ntail = hex::decode(nonce_tail_hex).ok()?;
    let sol = hex::decode(solution_hex).ok()?;

    let mut buf = Vec::with_capacity(140 + sol.len());
    buf.extend_from_slice(&ver);
    buf.extend_from_slice(&prev);
    buf.extend_from_slice(&merkle);
    buf.extend_from_slice(&res);
    buf.extend_from_slice(&ntime);
    buf.extend_from_slice(&nbits);
    buf.extend_from_slice(&en1);
    buf.extend_from_slice(&ntail);
    buf.extend_from_slice(&sol);

    clear_pbaas_non_canonical(&mut buf);
    let (_out, diff) = hash_buf(&buf);
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_vector_offline() {
        let ver_hex = "04000100";
        let prev_hex = "3e623ed10a8b154d1a7506a635c05da7491e253bdc797867ce73190000000000";
        let merkle_hex = "5f4ee6b72334ca0a982c51a6feaafe2527144e75bc49d25e86e79b6154cec08c";
        let res_hex = "05618a98cb49100ebadd77dfcb84b8502a3f284e6c4b64fc2e50071189323268";
        let ntime_hex = "f138356b";
        let nbits_hex = "8cac211b";
        let en1_hex = "ba4ed920";
        let ntail_hex = "01000000000000000000000000000000000000000000000000000000";
        let sol_hex = concat!(
            "fd4005090000000001040049de377a55490b20a0b627cdf46839f35c79bb6d69",
            "af50484400849f7d8c8d524f43f67fc136c4cc1e3b4c213360e0942a8e0d91f7",
            "43583284006cd2581a04361af5b8015c64d39ab44c60ead8317f9f5a9b6c4cf3",
            "bb3c0ad90465e39aae8027f3c2ff585e3b80f7a6f4f6d3cac102a33e4276f901",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000000000000000000000000000",
            "0000000000000000000000000000000000000000ba4ed920016eaa2800000000",
            "000000"
        );
        assert_eq!(sol_hex.len(), 2694);

        let diff = compute_actual_diff(
            ver_hex,
            prev_hex,
            merkle_hex,
            res_hex,
            ntime_hex,
            nbits_hex,
            en1_hex,
            ntail_hex,
            sol_hex,
        )
        .expect("actual difficulty should be computed");

        println!("Verified ACCEPTED share actual_diff = {diff:.8}");
        // Must beat sg.vipor.net pool target difficulty (~0.0083)
        assert!(diff > 0.0083, "expected diff > 0.0083, got {diff}");
    }
}