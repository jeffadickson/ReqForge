"""Packet priority classification for polyglot-gateway-demo."""


# @req[impl DEMO-PY-001@v1]
def classify_packet(dscp: int) -> str:
    if dscp >= 46:
        return "critical"
    if dscp >= 24:
        return "high"
    return "normal"
