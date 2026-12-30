// Project Name: vrsc-xproxy
// File: vendor/verushash/wrapper.cpp
// Author: Siptruk
// Change Log:
// - v1.2.2: Added VerusHash v2.3 C++ wrapper calling verusclhashfunction directly with getpmovescratch() matching verus_clhash.h struct layout and vaim hash_abi.cpp logic (full Write, rotate-left fill1/shuf2, cur[47] intermediate, seed reset, and aligned refresh pointer).

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <mutex>

#include "crypto/verus_hash.h"

namespace {
std::once_flag g_verus_init_flag;

void ensure_initialized() {
    std::call_once(g_verus_init_flag, []() {
        CVerusHashV2::init();
    });
}

// Low 8 bytes rotated left by 1, then duplicated (matches vaim hash_abi.cpp store_intermediate / shuf2).
inline void store_intermediate(unsigned char* dest, uint64_t intermediate) {
    unsigned char raw[8];
    std::memcpy(raw, &intermediate, sizeof(raw));
    unsigned char rot[8];
    for (int i = 0; i < 7; ++i) {
        rot[i] = raw[i + 1];
    }
    rot[7] = raw[0];
    std::memcpy(dest, rot, sizeof(rot));
    std::memcpy(dest + 8, rot, sizeof(rot));
}
} // namespace

extern "C" void vrsc_xproxy_hash_v2_3(const uint8_t* input, size_t input_len, uint8_t* out) {
    if (!input || !out) {
        return;
    }

    ensure_initialized();

    thread_local CVerusHashV2 hasher(SOLUTION_VERUSHHASH_V2_3);
    if (verusclhash_descr* desc = hasher.vclh.gethasherdescription()) {
        desc->seed.SetNull();
    }

    hasher.Reset();
    // 1. Absorb the entire input buffer (CVerusHashV2::Write stores any < 32-byte tail internally)
    hasher.Write(input, input_len);

    unsigned char* cur = hasher.CurBuffer();

    // 2. Prepare fill1 (rotate cur[0..16] left by 1 byte) and ch = cur[0]
    unsigned char fill1[16];
    std::memcpy(fill1, cur + 1, 15);
    fill1[15] = cur[0];
    const unsigned char ch = cur[0];

    // 3. Derive CLHash key from cur[0..32]
    u128* key = hasher.GenNewCLKey(cur);
    if (!key) {
        std::memset(out, 0, 32);
        return;
    }

    verusclhash_descr* desc = hasher.vclh.gethasherdescription();
    const uint32_t keysize = desc->keySizeInBytes;
    unsigned char* refresh = reinterpret_cast<unsigned char*>(key) + keysize;
    __m128i** p_move_scratch = hasher.vclh.getpmovescratch(refresh);

    // 4. Populate cur[47..64] and run VerusCLHash v2.3
    std::memcpy(cur + 48, fill1, 16);
    cur[47] = ch;
    const uint64_t intermediate =
        hasher.vclh.verusclhashfunction(key, cur, hasher.vclh.keyMask, p_move_scratch);

    // 5. Inject rotated intermediate into cur[48..64], low byte into cur[47], and run keyed Haraka512
    store_intermediate(cur + 48, intermediate);
    cur[47] = static_cast<unsigned char>(intermediate & 0xffu);

    const u128* round_key = key + (intermediate & 511u);
    static bool printed = false;
    if (!printed) {
        printed = true;
        fprintf(stderr, "DBG len=%zu intermediate=%016llx keyMask=%u ofs=%u cur=",
                input_len,
                static_cast<unsigned long long>(intermediate),
                hasher.vclh.keyMask,
                keysize >> 4);
        for (int i = 0; i < 32; ++i) {
            fprintf(stderr, "%02x", cur[i]);
        }
        fprintf(stderr, "\n");
    }
    (*CVerusHashV2::haraka512KeyedFunction)(out, cur, round_key);
}