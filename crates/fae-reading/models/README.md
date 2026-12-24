These are PP-OCRv6_tiny_det and PP-OCRv6_tiny_rec from PaddleOCR by PaddlePaddle, unchanged, under the
Apache License 2.0:

- `find.onnx`: https://huggingface.co/PaddlePaddle/PP-OCRv6_tiny_det_onnx
- `read.onnx`: https://huggingface.co/PaddlePaddle/PP-OCRv6_tiny_rec_onnx
- `letters.txt`: the `character_dict` from the second one's `inference.yml`, one in each line

These are from potion-base-8M by the Minish Lab, under the MIT License in `LICENSE-potion`:
https://huggingface.co/minishlab/potion-base-8M

- `words.txt`: the words and parts of words from its `tokenizer.json`, one in each line
- `meanings.bin`: the first 128 of the 256 numbers for each of them, times 127 / 35.72 and rounded
  to one signed byte
