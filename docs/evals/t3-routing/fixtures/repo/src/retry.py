def backoff(attempt: int, base: float = 0.5, cap: float = 8.0) -> float:
    """Seconds to wait before retry number `attempt`, starting at 0."""
    return min(cap, base * 2 ** attempt)


def should_retry(status: int) -> bool:
    return status == 429 or 500 <= status < 600
