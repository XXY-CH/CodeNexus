#!/usr/bin/env python3
"""Measure a disposable nine-language Compose stack after verify_compose.py."""

import argparse
import math
import os
from statistics import median

from verify_compose import PROBLEM, SAMPLE, SAMPLES, http_requests, student_api


# Identical integer range and input-dependent work. The zero case measures
# launch and minimal I/O. Positive input runs a recurrence, negative input
# also sorts the generated values. All intermediate products fit in int32.
PYTHON = """n = int(input())
x = 17
values = []
for _ in range(abs(n)):
    x = (x * 97 + 23) % 1000003
    if n < 0:
        values.append(x)
if n < 0:
    values.sort()
    x = values[len(values) // 2]
print(x)
"""
C = r"""#include <stdio.h>
#include <stdlib.h>
int cmp(const void *a, const void *b) {
    return *(const int *)a - *(const int *)b;
}
int main(void) {
    int n, x = 17;
    if (scanf("%d", &n) != 1) return 1;
    int *values = n < 0 ? (int *)malloc(-n * sizeof(int)) : NULL;
    for (int i = 0; i < abs(n); ++i) {
        x = (x * 97 + 23) % 1000003;
        if (n < 0) values[i] = x;
    }
    if (n < 0) {
        qsort(values, -n, sizeof(int), cmp);
        x = values[-n / 2];
    }
    printf("%d\n", x);
    free(values);
}
"""
CPP = "#include <algorithm>\n" + C.replace("qsort(values, -n, sizeof(int), cmp)", "std::sort(values, values - n)")
JAVA = """import java.io.*;
import java.util.Arrays;
class Main {
    public static void main(String[] args) throws Exception {
        int n = Integer.parseInt(new BufferedReader(new InputStreamReader(System.in)).readLine());
        int x = 17;
        int[] values = new int[Math.max(-n, 0)];
        for (int i = 0; i < Math.abs(n); i++) {
            x = (x * 97 + 23) % 1000003;
            if (n < 0) values[i] = x;
        }
        if (n < 0) {
            Arrays.sort(values);
            x = values[-n / 2];
        }
        System.out.println(x);
    }
}
"""
RUST = """fn main() {
    let mut input = String::new();
    std::io::stdin().read_line(&mut input).unwrap();
    let n: i32 = input.trim().parse().unwrap();
    let mut x = 17;
    let mut values = vec![0; (-n).max(0) as usize];
    for i in 0..n.unsigned_abs() as usize {
        x = (x * 97 + 23) % 1000003;
        if n < 0 { values[i] = x; }
    }
    if n < 0 {
        values.sort_unstable();
        x = values[values.len() / 2];
    }
    println!("{}", x);
}
"""
GO = """package main
import ("fmt"; "sort")
func main() {
    var n int
    fmt.Scan(&n)
    x, count := 17, n
    var values []int
    if n < 0 {
        count = -n
        values = make([]int, count)
    }
    for i := 0; i < count; i++ {
        x = (x * 97 + 23) % 1000003
        if n < 0 { values[i] = x }
    }
    if n < 0 {
        sort.Ints(values)
        x = values[count / 2]
    }
    fmt.Println(x)
}
"""
NODE = """const n = Number(require('fs').readFileSync(0, 'utf8'));
let x = 17;
const values = new Int32Array(Math.max(-n, 0));
for (let i = 0; i < Math.abs(n); i++) {
    x = (x * 97 + 23) % 1000003;
    if (n < 0) values[i] = x;
}
if (n < 0) {
    values.sort();
    x = values[Math.floor(values.length / 2)];
}
console.log(x);
"""
PROGRAMS = {
    "cpp": CPP, "cpp20": CPP, "c11": C, "rust": RUST, "go": GO,
    "java": JAVA, "nodejs": NODE, "pypy3": PYTHON, "python3": PYTHON,
}


def reference(n):
    x = 17
    values = []
    for _ in range(abs(n)):
        x = (x * 97 + 23) % 1000003
        if n < 0:
            values.append(x)
    return sorted(values)[len(values) // 2] if n < 0 else x


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--port", type=int, default=int(os.getenv("CODENEXUS_PORT", "8080")))
    parser.add_argument("--rounds", type=int, default=11)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("rounds must be positive")
    address = f"127.0.0.1:{args.port}"
    api = student_api(http_requests(address), "http://" + address)
    cases = {n: str(reference(n)) for n in (0, 4_000_000, -200_000)}
    print("language,launch_us,recurrence_us,sort_us,multiplier,startup_ms", flush=True)
    baseline = None
    for lang, program in PROGRAMS.items():
        measurements = {n: [] for n in cases}
        for _ in range(args.rounds):
            for n, expected in cases.items():
                feedback = api("POST", SAMPLES, payload={
                    "scope": SAMPLE["scope"], "problem_id": PROBLEM, "revision": "v1",
                    "language": lang, "source": program, "custom_input": f"{n}\n",
                    "custom_expected": expected,
                })
                if feedback["result"] != "accepted" or feedback["actual"]["text"].strip() != expected:
                    raise RuntimeError(f"{lang} {n}: {feedback['result']}")
                charged = feedback["judged_cpu_time_us"]
                if not 0 < charged <= feedback["cpu_time_us"]:
                    raise RuntimeError(f"{lang} {n}: inconsistent CPU counters")
                measurements[n].append(charged)
        launch, recurrence, sorting = (median(values) for values in measurements.values())
        work = (recurrence - launch, sorting - launch)
        if min(work) <= 0:
            raise RuntimeError(f"{lang}: noise exceeds workload, repeat on an idle node")
        if lang == "cpp":
            baseline = launch, work
        base_launch, base_work = baseline
        ratio = math.sqrt((work[0] / base_work[0]) * (work[1] / base_work[1]))
        factor = max(1, min(8, math.floor(ratio * 2 + 0.5) / 2))
        # Ignore sub-millisecond variation before rounding up in 5 ms steps.
        excess = launch - factor * base_launch
        allowance = 5 * math.ceil(excess / 5000) if excess >= 1000 else 0
        print(lang, launch, recurrence, sorting, factor, allowance, sep=",", flush=True)


if __name__ == "__main__":
    main()
