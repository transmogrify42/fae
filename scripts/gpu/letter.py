# letter.py [letter|click|move]: shows a large letter, another one for each key or click, or while the mouse is in the right half.
import sys, tkinter as tk
what = sys.argv[1] if len(sys.argv) > 1 else "letter"
w = tk.Tk(); w.attributes("-fullscreen", True)
l = tk.Label(w, text="", bg="white", fg="black", font=("DejaVu Sans", 300)); l.pack(fill="both", expand=True)
n = 0
def key(_):
    global n; n += 1
    l.configure(text="■■■" if n % 2 else "", bg="white")
def move(event): l.configure(text="■■■" if event.x_root > w.winfo_screenwidth() / 2 else "")
if what == "move": w.bind("<Motion>", move)
else: w.bind("<ButtonPress>" if what == "click" else "<KeyPress>", key)
w.after(1500, w.focus_force); w.mainloop()
