#![cfg(kani)]

#[path = "../../src/theme/vsix/limits.rs"]
mod limits;

use limits::Limit;

#[kani::proof]
fn vsix_entry_limits() {
    const MAX_BYTES: u128 = 100 * 1024 * 1024;
    let total: u64 = kani::any();
    let size: u64 = kani::any();
    let packed: u64 = kani::any();
    let sum = u128::from(total) + u128::from(size);
    let within_ratio = u128::from(size) <= 200 * u128::from(packed);

    match limits::add_entry(total, size, packed) {
        Ok(next) => {
            assert_eq!(u128::from(next), sum);
            assert!(sum <= MAX_BYTES && within_ratio);
            kani::cover!(size == 0 && packed == 0, "empty entry");
            kani::cover!(sum == MAX_BYTES && size == 200 && packed == 1, "both limits exact");
            kani::cover!(packed == u64::MAX && size > 0, "ratio product exceeds u64");
        }
        Err(Limit::Uncompressed) => {
            assert!(sum > MAX_BYTES);
            kani::cover!(sum == MAX_BYTES + 1 && within_ratio, "one byte over the archive limit");
            kani::cover!(total == 1 && size == u64::MAX, "archive sum exceeds u64");
        }
        Err(Limit::Ratio) => {
            assert!(sum <= MAX_BYTES && !within_ratio);
            kani::cover!(size == 201 && packed == 1, "one byte over the ratio limit");
        }
    }
}
