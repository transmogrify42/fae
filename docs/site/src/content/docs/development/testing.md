---
title: Testing
description: Scripts that test packages, old systems, clusters and GPUs, and measure speed.
---

Most tests run with one command, and you should run it after every change:

```sh
cargo test --workspace
```

Some things can't be tested this way, because they need an old Linux system, several servers, a GPU or a slow network. For these, there are scripts. You only need them if your change affects one of these areas. Run them from the main folder of the repository. The first lines of each script explain its options.

| Script | Purpose |
| --- | --- |
| `scripts/test-rocky8.sh` | Builds and tests on Rocky Linux 8, the oldest supported system |
| `scripts/test-packages.sh` | Installs, updates and removes the packages on clean systems |
| `scripts/test-cluster.sh` | Runs a gateway and ten servers on this computer, and breaks them |
| `scripts/test-gpu.sh` | Runs all tests that need a GPU |
| `scripts/check-encoders.py` | Encodes a second of video in every format that a GPU claims, and checks it. Needs FFmpeg |
| `scripts/benchmark.sh` | Measures frame rate, delay and CPU use |
| `scripts/slow-link.py` | Simulates a network with delay, loss and little bandwidth |

## Tested GPUs

So far, `fae probe` was tested on one real GPU, an NVIDIA Tesla T4 with Rocky Linux 8. All video formats that it found also worked ([results](https://github.com/transmogrify42/fae/blob/main/docs/results/nvidia-t4-rocky8.json)). If you have another GPU, your results from `scripts/check-encoders.py` would help.
