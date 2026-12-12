"""Optional Tk overlay helper. Input is one JSON string/null per line on stdin."""
import ctypes
import ctypes.util
import json
import queue
import sys
import threading
import tkinter as tk


def make_click_through(window):
    if sys.platform == "darwin":
        objc = ctypes.CDLL(ctypes.util.find_library("objc"))
        objc.objc_getClass.restype = ctypes.c_void_p
        objc.objc_getClass.argtypes = [ctypes.c_char_p]
        objc.sel_registerName.restype = ctypes.c_void_p
        objc.sel_registerName.argtypes = [ctypes.c_char_p]
        send = objc.objc_msgSend
        send.restype = ctypes.c_void_p
        send.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
        selector = lambda name: objc.sel_registerName(name.encode())
        app = send(objc.objc_getClass(b"NSApplication"), selector("sharedApplication"))
        windows = send(app, selector("windows"))
        count = send(windows, selector("count"))
        get_at = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_ulong)(("objc_msgSend", objc))
        send_bool = ctypes.CFUNCTYPE(None, ctypes.c_void_p, ctypes.c_void_p, ctypes.c_bool)(("objc_msgSend", objc))
        for index in range(count):
            native = get_at(windows, selector("objectAtIndex:"), index)
            title = send(native, selector("title"))
            c_string = send(title, selector("UTF8String"))
            if c_string and ctypes.string_at(c_string) == b"RhythStats selection overlay":
                send_bool(native, selector("setIgnoresMouseEvents:"), True)
                return True
        return False

    x11 = ctypes.CDLL(ctypes.util.find_library("X11"))
    fixes = ctypes.CDLL(ctypes.util.find_library("Xfixes"))
    x11.XOpenDisplay.restype = ctypes.c_void_p
    x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
    display = x11.XOpenDisplay(None)
    if not display:
        return False
    fixes.XFixesQueryExtension.argtypes = [ctypes.c_void_p, ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int)]
    event_base, error_base = ctypes.c_int(), ctypes.c_int()
    if not fixes.XFixesQueryExtension(display, ctypes.byref(event_base), ctypes.byref(error_base)):
        return False
    fixes.XFixesCreateRegion.restype = ctypes.c_ulong
    fixes.XFixesCreateRegion.argtypes = [ctypes.c_void_p, ctypes.c_void_p, ctypes.c_int]
    fixes.XFixesSetWindowShapeRegion.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]
    fixes.XFixesDestroyRegion.argtypes = [ctypes.c_void_p, ctypes.c_ulong]
    x11.XFlush.argtypes = [ctypes.c_void_p]
    x11.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.c_void_p), ctypes.POINTER(ctypes.c_uint)]
    x11.XFree.argtypes = [ctypes.c_void_p]
    region = fixes.XFixesCreateRegion(display, None, 0)
    fixes.XFixesSetWindowShapeRegion(display, window.winfo_id(), 2, 0, 0, region)
    root_id, parent, children, count = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.c_void_p(), ctypes.c_uint()
    if x11.XQueryTree(display, window.winfo_id(), ctypes.byref(root_id), ctypes.byref(parent), ctypes.byref(children), ctypes.byref(count)):
        if parent.value and parent.value != root_id.value:
            fixes.XFixesSetWindowShapeRegion(display, parent.value, 2, 0, 0, region)
        if children.value:
            x11.XFree(children)
    fixes.XFixesDestroyRegion(display, region)
    x11.XFlush(display)
    return True


root = tk.Tk()
root.title("RhythStats selection overlay")
root.overrideredirect(True)
root.attributes("-topmost", True)
root.configure(bg="#141824")
label = tk.Label(root, bg="#141824", fg="#eaf4ff", justify="left", anchor="w", padx=16, pady=12, font=("TkDefaultFont", 12))
label.pack(fill="both", expand=True)
root.update_idletasks()
root.update()
try:
    if not make_click_through(root):
        root.destroy()
        sys.exit(1)
except (AttributeError, OSError, TypeError):
    root.destroy()
    sys.exit(1)
root.withdraw()
messages = queue.SimpleQueue()


def read_messages():
    for line in sys.stdin:
        try:
            messages.put(json.loads(line))
        except ValueError:
            pass
    messages.put(None)
    messages.put(StopIteration)


threading.Thread(target=read_messages, daemon=True).start()


def update():
    while not messages.empty():
        text = messages.get()
        if text is StopIteration:
            root.destroy()
            return
        if not text or not isinstance(text, str):
            root.withdraw()
            continue
        label.config(text="\n".join(text.splitlines()[:8]))
        root.update_idletasks()
        width, height = 360, root.winfo_reqheight()
        root.geometry(f"{width}x{height}+{root.winfo_screenwidth() - width - 16}+16")
        root.deiconify()
    root.after(50, update)


root.after(50, update)
root.mainloop()
