// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0
module tb_spade_packed_connectivity;
    logic clk = 1'b0;
    logic [11:0] data = 12'd0;
    logic [3:0] salt = 4'd0;
    logic write_enable = 1'b0;
    logic [1:0] address = 2'd0;
    wire [114:0] translated;
    wire [114:0] reference_value;
    wire [12:0] storage_value;
    wire [12:0] reference_storage;
    logic [7:0] expected_cells [4];
    integer sample;
    integer checks = 0;
    integer storage_checks = 0;

    always #5 clk = ~clk;

    spade_packed_connectivity dut (
        .data_i(data), .salt_i(salt), .output__(translated)
    );
    reference_spade_packed_connectivity reference_dut (
        .data(data), .salt(salt), .words(reference_value[114:103]),
        .upper(reference_value[102:95]), .joined(reference_value[94:89]),
        .repeated(reference_value[88:77]), .same(reference_value[76]),
        .single(reference_value[75:72]), .fills(reference_value[71:64]),
        .boundary(reference_value[63:4]), .edge_bit(reference_value[3]),
        .selected(reference_value[2:0])
    );
    spade_indexed_storage storage_dut (
        .clk_i(clk), .write_enable_i(write_enable), .address_i(address),
        .data_i(data[7:0]), .output__(storage_value)
    );
    reference_spade_indexed_storage reference_storage_dut (
        .clk(clk), .write_enable(write_enable), .address(address),
        .data(data[7:0]), .word_value(reference_storage[12:5]),
        .selected(reference_storage[4:1]), .selected_bit(reference_storage[0])
    );

    task automatic check_packed;
        logic [3:0] low_word;
        logic [3:0] middle_word;
        logic [3:0] high_word;
        logic [114:0] expected;
        low_word = data[3:0];
        middle_word = low_word | salt;
        high_word = middle_word ^ salt;
        expected = {{high_word, middle_word, low_word},
                    {high_word, middle_word}, {data[2:0], data[11:9]},
                    {4{data[2:0]}}, data[2:0] == data[4:2],
                    4'hf, 8'hf0, {5{data}}, data[11], high_word[3:1]};
        if (translated !== reference_value)
            $fatal(1, "FAIL: packed connectivity differs from native RTL at %0d", checks);
        if (translated !== expected)
            $fatal(1, "FAIL: packed connectivity differs from independent expectation at %0d", checks);
        checks = checks + 1;
    endtask

    task automatic check_storage;
        logic [7:0] expected_word;
        expected_word = expected_cells[address];
        if (storage_value !== reference_storage)
            $fatal(1, "FAIL: indexed storage differs from native RTL at %0d", storage_checks);
        if (storage_value !== {expected_word, expected_word[7:4], expected_word[0]})
            $fatal(1, "FAIL: indexed storage differs from independent expectation at %0d", storage_checks);
        storage_checks = storage_checks + 1;
    endtask

    initial begin
        #1;
        check_packed();
        check_storage();
        for (sample = 0; sample < 65536; sample = sample + 1) begin
            @(negedge clk);
            data = 12'(sample >> 4);
            salt = 4'(sample);
            address = 2'(sample >> 2);
            write_enable = sample % 3 != 0;
            #1;
            check_packed();
            check_storage();
            @(posedge clk);
            if (write_enable) expected_cells[address] = data[7:0];
            #1;
            check_storage();
        end
        $display("packed connectivity: %0d exhaustive/directed comparisons", checks);
        $display("indexed storage: %0d asynchronous/clocked comparisons", storage_checks);
        $display("PASS");
        $finish;
    end
endmodule
