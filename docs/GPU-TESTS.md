# Tests waiting for a GPU machine

The GPU machine starts once, when the code for every test below is written. New tests go
on this list, so that they don't start it by themselves. The code for all of these is
ready, and `scripts/test-gpu.sh` runs them in one go.

All of the first list ran on December 23, 2026 ([results](results/streaming-t4.md)). Next:

1. A slow and lossy connection to a GPU desktop, and a second person on a fast one.
2. 4K with the viewer on another computer, to see what Fae itself can do.
3. One-pixel color lines and small colored text with NVENC while something moves.
4. Everything in `scripts/test-gpu.sh` again after larger changes to drawing or encoding.
5. Four people in one desktop, one on the poor link, with the viewers on another computer: the
   others keep their frame rate.
