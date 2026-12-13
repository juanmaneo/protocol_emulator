// SPDX-FileCopyrightText: 2026 Juan Manuel CABA <contact@juan.email>
// SPDX-License-Identifier: Apache-2.0

use xtask::Task;

#[test]
fn benchmark_rejects_invalid_cycle_counts_through_the_task_api() {
    for cycles in ["0", "nope"] {
        let error = Task::Benchmark(cycles.to_owned())
            .run(std::path::Path::new("."))
            .expect_err("invalid benchmark cycle count must fail");
        assert!(error.to_string().contains("positive integer"), "{error:#}");
    }
}
