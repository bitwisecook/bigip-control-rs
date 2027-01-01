// Copyright (C) 2026 James Deucker (bitwisecook) <https://github.com/bitwisecook>
// SPDX-License-Identifier: MIT

//! A cache on one driver of a device, and the writes of another driver.

use std::{sync::Arc, time::Duration};

use bigip_adaptor::{
    Bound, CacheOptions, Cached, Changes, Read, Source, Writes, codec::rest::RestCodec,
    port::Transactions,
};
use bigip_control::Call;
use bigip_transport_fixture::Device;

const POOL: &str = "/Common/kept";

pub struct Kept {
    cache: Cached,
    writes: Writes,
}

impl Kept {
    /// A filled cache, beside the writes of `codec`.
    pub fn beside<C: Source + Transactions + 'static>(codec: C) -> Self {
        let (codec, changes) = (Arc::new(codec), Changes::default());
        let other = Arc::new(RestCodec::new(Device::with_pool(POOL, &[])));
        let age = Duration::from_mins(5);
        let options = CacheOptions::new(age);
        let cache = Cached::new(other, options, &changes);
        let writes = changes.watch(Writes {
            transactions: codec.clone(),
            source: codec,
        });
        let source = Bound::Codec(Arc::new(cache.clone()));
        let read = Read::kind("ltm pool").whole();
        bigip_adaptor::load_kept(&Call::new(), "edge", &source, &read, age).unwrap();
        assert_ne!(cache.status().entries, 0);
        Self { cache, writes }
    }

    pub fn writes(&self) -> &dyn Transactions {
        &*self.writes.transactions
    }

    /// Checks that the cache is empty, and how many writes are in doubt.
    pub fn is_empty(&self, in_doubt: usize) {
        let status = self.cache.status();
        assert_eq!((status.entries, status.writes), (0, in_doubt));
    }
}
