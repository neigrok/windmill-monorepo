# Calls the library as Kotlin does and lets it crash on the way: by `crash`, by an object whose memory is all zeros, or by a
# stack too small for the call.
import ctypes
import sys
import threading


class Buffer(ctypes.Structure):
    _fields_ = [("capacity", ctypes.c_uint64), ("len", ctypes.c_uint64), ("data", ctypes.c_void_p)]


class Status(ctypes.Structure):
    _fields_ = [("code", ctypes.c_int8), ("error", Buffer)]


library, name = ctypes.CDLL(sys.argv[1]), sys.argv[2]
status = Status()

on_probe = name.startswith("probe_")
if on_probe:
    make = library.uniffi_device_android_fn_constructor_probe_new
    make.restype = ctypes.c_uint64
    handle = make(ctypes.byref(status))
else:
    zeros = ctypes.create_string_buffer(1 << 20)
    handle = (ctypes.addressof(zeros) + 4096) & ~15

call = getattr(library, f"uniffi_device_android_fn_method_{name}")
call.restype = None if name == "probe_crash" else Buffer
arguments = ctypes.c_uint64(handle), ctypes.byref(status)
if name == "probe_answer_vectors":
    threading.stack_size(1 << 16)
    small = threading.Thread(target=call, args=arguments)
    small.start()
    small.join()
else:
    call(*arguments)
print("it did not crash, and answered", status.code)
