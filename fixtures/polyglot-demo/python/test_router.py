from router import classify_packet


# @req[verify DEMO-PY-001@v1]
def test_classify_packet_tiers():
    assert classify_packet(46) == "critical"
    assert classify_packet(63) == "critical"
    assert classify_packet(24) == "high"
    assert classify_packet(10) == "normal"


if __name__ == "__main__":
    test_classify_packet_tiers()
