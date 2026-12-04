#!/usr/bin/env python3
"""Clica (botão 1) na posição x y relativa à janela X11 dada pelo id."""
import ctypes
import sys

x11 = ctypes.cdll.LoadLibrary("libX11.so.6")
xtst = ctypes.cdll.LoadLibrary("libXtst.so.6")
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XOpenDisplay.argtypes = [ctypes.c_char_p]
x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
x11.XDefaultRootWindow.restype = ctypes.c_ulong
x11.XTranslateCoordinates.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_int, ctypes.c_int,
                                      ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_int), ctypes.POINTER(ctypes.c_ulong)]
x11.XFlush.argtypes = [ctypes.c_void_p]
xtst.XTestFakeMotionEvent.argtypes = [ctypes.c_void_p, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_ulong]
xtst.XTestFakeButtonEvent.argtypes = [ctypes.c_void_p, ctypes.c_uint, ctypes.c_int, ctypes.c_ulong]

dpy = x11.XOpenDisplay(None)
win, x, y = int(sys.argv[1], 0), int(sys.argv[2]), int(sys.argv[3])
rx, ry, child = ctypes.c_int(), ctypes.c_int(), ctypes.c_ulong()
x11.XTranslateCoordinates(dpy, win, x11.XDefaultRootWindow(dpy), x, y, ctypes.byref(rx), ctypes.byref(ry), ctypes.byref(child))
import time
# GTK precisa ver o ponteiro entrar no widget antes do clique
for dx in (3, 0):
    xtst.XTestFakeMotionEvent(dpy, -1, rx.value + dx, ry.value, 0)
    x11.XFlush(dpy)
    time.sleep(0.15)
xtst.XTestFakeButtonEvent(dpy, 1, 1, 0)
x11.XFlush(dpy)
time.sleep(0.08)
xtst.XTestFakeButtonEvent(dpy, 1, 0, 0)
x11.XFlush(dpy)
time.sleep(0.1)
