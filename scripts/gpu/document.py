# Thirty pages of ordinary text with headings.
import random; random.seed(4)
words = "the of to and in is that for on with as it was by this from at are be have not or which wind tunnel model pressure flow measured results table surface angle velocity section report value between during first second lower upper data shows method".split()
out = ["<html><body style='font-family:DejaVu Serif;font-size:12pt'>"]
for c in range(73):
    out.append(f"<h2>{c+1}. {' '.join(random.choices(words, k=4)).capitalize()}</h2>")
    for _ in range(3): out.append("<p>" + ". ".join(' '.join(random.choices(words, k=random.randint(8,18))).capitalize() for _ in range(6)) + ".</p>")
open("report.html","w").write("\n".join(out))
