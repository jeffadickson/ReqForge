# Polyglot Gateway Demo Requirements

### r[DEMO-RUST-001@v1] Packet CRC-8 Integrity
The Rust framing layer shall compute an 8-bit CRC (polynomial `0x07`) over packet payloads.
<!-- acceptance: Unit test verifies known test vectors and executes the crc8 implementation span. -->

### r[DEMO-PY-001@v1] Packet Priority Classification
The Python routing engine shall classify packets with DSCP >= 46 as `critical`, >= 24 as `high`, and all others as `normal`.
<!-- acceptance: Pytest suite checks all priority tiers with coverage over classify_packet. -->

### r[DEMO-CPP-001@v1] Token Bucket Rate Limiter
The C++ ingress limiter shall allow bursts up to `capacity` tokens and reject packets when tokens are depleted.
<!-- acceptance: C++ test suite verifies refill, consume, and rejection paths with line coverage. -->

### r[DEMO-SV-001@v1] Synchronous FIFO Write/Read Datapath
The SystemVerilog `sync_fifo` module shall enqueue data on `wr_en && !full` and dequeue in FIFO order on `rd_en && !empty`.
<!-- acceptance: Cocotb simulation passes and Verilator coverage witnesses the always_ff write/read span. -->

### r[DEMO-GAP-001@v1] Untraced Telemetry Export
The gateway shall emit Prometheus metrics on `/metrics`.
<!-- acceptance: Intentionally untraced in demo to exercise T0_UNTRACED detection. -->

### r[DEMO-FAKE-001@v1] Anti-Gaming Empty Verify Rejection
The gateway shall validate packet lengths before forwarding.
<!-- acceptance: Intentionally paired with an assertion-free verify test to prove T2 anti-gaming rejection. -->

### r[DEMO-STALE-001@v2] Versioned Header Validation
The gateway shall enforce v2 extended header checksums.
<!-- acceptance: Code annotation still pinned at @v1 to demonstrate automatic STALE_SPEC detection. -->

### r[DEMO-REV-001@v1] Hardware Reset Timing Margin
The external board reset pulse shall remain asserted for at least 4 clock cycles.
<!-- acceptance: Verified by hash-pinned manual review inspection. -->

### r[DEMO-CS-001@v1] C# Gateway Endpoint Configuration Validation
The .NET control plane `ConfigLoader` shall parse `host:port` endpoints and reject ports outside `[1, 65535]`.
<!-- acceptance: .NET TRX test suite passes and Cobertura witnesses ParseEndpoint execution. -->
<!-- tags: csharp, config, control-plane -->

