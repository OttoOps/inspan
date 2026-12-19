pub const MAX_UNCOMPRESSED: u64 = 100 * 1024 * 1024;
pub const MAX_RATIO: u64 = 200;

pub(super) enum Limit {
    Uncompressed,
    Ratio,
}

pub(super) fn add_entry(total: u64, size: u64, packed: u64) -> Result<u64, Limit> {
    let next = total.saturating_add(size);
    if next > MAX_UNCOMPRESSED {
        return Err(Limit::Uncompressed);
    }
    if size > packed.saturating_mul(MAX_RATIO) {
        return Err(Limit::Ratio);
    }
    Ok(next)
}
