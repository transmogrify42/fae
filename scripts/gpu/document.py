# Thirty pages of ordinary text with headings, a long page for browsers, and a table.
import random; random.seed(4)
words = "the of to and in is that for on with as it was by this from at are be have not or which wind tunnel model pressure flow measured results table surface angle velocity section report value between during first second lower upper data shows method".split()
out = ["<html><body style='font-family:DejaVu Serif;font-size:12pt'>"]
for c in range(73):
    out.append(f"<h2>{c+1}. {' '.join(random.choices(words, k=4)).capitalize()}</h2>")
    for _ in range(3): out.append("<p>" + ". ".join(' '.join(random.choices(words, k=random.randint(8,18))).capitalize() for _ in range(6)) + ".</p>")
open("report.html","w").write("\n".join(out))
def text(n): return ". ".join(' '.join(random.choices(words, k=random.randint(8,18))).capitalize() for _ in range(n)) + "."
with open("page.html", "w") as f:
    f.write("<!DOCTYPE html><meta charset=utf-8><title>Report</title><body style='font:16px/1.5 DejaVu Serif,serif;max-width:840px;margin:40px auto'>")
    for c in range(400): f.write(f"<h2>{c+1}. {' '.join(random.choices(words, k=3)).capitalize()}</h2>" + "".join(f"<p>{text(4)}</p>" for _ in range(3)))
with open("table.csv", "w") as f:
    for r in range(3000): f.write(",".join([random.choice(words).capitalize()] + [f"{random.uniform(0, 5000):.2f}" for _ in range(14)]) + "\n")
