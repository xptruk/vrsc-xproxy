// Project Name: vrsc-xproxy
// File: src/stratum/mux.rs
// Author: Siptruk
// Change Log:
// - v1.2.4: Added max_slots() and prefix_bytes() helpers for graceful capacity-exhaustion logging without panicking.
// - v1.0.0: Initial public release with extranonce2 prefix allocator and recycling pool to avoid nonce collisions.

use std::collections::VecDeque;

pub struct ExtranonceMux {
    prefix_bytes: usize,
    next_slot: u32,
    max_slots: u32,
    recycled: VecDeque<u32>,
}

impl ExtranonceMux {
    pub fn new(prefix_bytes: usize) -> Self {
        let max_slots = match prefix_bytes {
            1 => 0xFF,
            2 => 0xFFFF,
            _ => 0xFF,
        };
        Self {
            prefix_bytes,
            next_slot: 1,
            max_slots,
            recycled: VecDeque::new(),
        }
    }

    pub fn max_slots(&self) -> u32 {
        self.max_slots
    }

    pub fn prefix_bytes(&self) -> usize {
        self.prefix_bytes
    }

    pub fn allocate_prefix(&mut self) -> Option<String> {
        let slot = if let Some(s) = self.recycled.pop_front() {
            s
        } else if self.next_slot <= self.max_slots {
            let s = self.next_slot;
            self.next_slot += 1;
            s
        } else {
            return None;
        };

        let hex_prefix = match self.prefix_bytes {
            2 => format!("{:04x}", slot),
            _ => format!("{:02x}", slot),
        };
        Some(hex_prefix)
    }

    pub fn release_prefix(&mut self, prefix_hex: &str) {
        if let Ok(slot) = u32::from_str_radix(prefix_hex, 16) {
            self.recycled.push_back(slot);
        }
    }

    /// Build downstream extranonce1 and reduced extranonce2_size.
    /// If upstream does not expose enough extranonce2 space, passes values through unchanged.
    pub fn derive_worker_extranonce(
        &self,
        upstream_en1: &str,
        upstream_en2_size: usize,
        slot_prefix: &str,
    ) -> (String, usize) {
        if upstream_en2_size > self.prefix_bytes {
            (
                format!("{}{}", upstream_en1, slot_prefix),
                upstream_en2_size - self.prefix_bytes,
            )
        } else {
            (upstream_en1.to_string(), upstream_en2_size)
        }
    }

    /// Prepend the worker's slot prefix to extranonce2 before forwarding mining.submit to upstream.
    pub fn rewrite_submit_extranonce2(
        &self,
        upstream_en2_size: usize,
        slot_prefix: &str,
        worker_en2: &str,
    ) -> String {
        if upstream_en2_size > self.prefix_bytes && !worker_en2.starts_with(slot_prefix) {
            format!("{}{}", slot_prefix, worker_en2)
        } else {
            worker_en2.to_string()
        }
    }
}