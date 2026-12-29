# Shows a large letter, another one for each key.
import tkinter as tk
w = tk.Tk(); w.attributes("-fullscreen", True)
l = tk.Label(w, text="", bg="white", fg="black", font=("DejaVu Sans", 300)); l.pack(fill="both", expand=True)
n = 0
def key(_):
    global n; n += 1
    l.configure(text="■■■" if n % 2 else "", bg="white")
w.bind("<KeyPress>", key); w.after(1500, w.focus_force); w.mainloop()
