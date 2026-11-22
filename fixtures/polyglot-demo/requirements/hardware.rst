Hardware Formal Requirements
============================

.. req:: Synchronous FIFO Overflow Safety
   :id: DEMO-SV-002
   :version: 1
   :tags: rtl, formal, safety
   :links: DEMO-SV-001
   :verification: SymbiYosys proves p_no_overflow and reaches c_fifo_full cover property.

   The SystemVerilog `sync_fifo` write pointer shall remain stable whenever `full` is asserted.
