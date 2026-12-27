---
title: Testing
description: Scripts that test packages, old systems, clusters and GPUs, and measure speed.
---

`cargo test --workspace` runs most of Fae's tests. This page is about the others, which need more than that: an old Linux system, several servers, a GPU or a bad
network. It also shows how to measure how fast Fae is.

Run these scripts from the repository. Each one explains its options in its first lines.

| Script | Purpose |
| --- | --- |
| `scripts/test-rocky8.sh` | Builds and tests on Rocky Linux 8, the oldest supported system |
| `scripts/test-packages.sh` | Installs, updates and removes the packages on clean systems |
| `scripts/test-cluster.sh` | Runs a gateway and ten servers on this computer, and breaks them |
| `scripts/test-gpu.sh` | Runs all tests that need a GPU |
| `scripts/check-encoders.py` | Encodes a second of video in every format that a GPU claims, and checks it. Needs FFmpeg |
| `scripts/benchmark.sh` | Measures frame rate, delay and CPU use |
| `scripts/slow-link.py` | Simulates a network with delay, loss and little bandwidth |

`fae probe` is tested on one real GPU, an NVIDIA Tesla T4 on Rocky Linux 8. Every format that it claimed passed
([results](https://github.com/transmogrify42/fae/blob/main/docs/results/nvidia-t4-rocky8.json)).
