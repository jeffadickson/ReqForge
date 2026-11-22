"""Cocotb simulation testbench for sync_fifo.sv."""

try:
    import cocotb
    from cocotb.clock import Clock
    from cocotb.triggers import RisingEdge
except ImportError:
    cocotb = None


# @req[verify DEMO-SV-001@v1 test=test_sync_fifo.test_fifo_push_pop]
async def test_fifo_push_pop(dut):
    cocotb.start_soon(Clock(dut.clk, 10, units="ns").start())
    dut.rst_n.value = 0
    dut.wr_en.value = 0
    dut.rd_en.value = 0
    await RisingEdge(dut.clk)
    dut.rst_n.value = 1
    await RisingEdge(dut.clk)

    # Enqueue 0xA5 and verify FIFO readback
    dut.wr_en.value = 1
    dut.wr_data.value = 0xA5
    await RisingEdge(dut.clk)
    dut.wr_en.value = 0
    dut.rd_en.value = 1
    await RisingEdge(dut.clk)
    assert int(dut.rd_data.value) == 0xA5
