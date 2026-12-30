# Takes and gives back ports as fast as it can, listening on each, as other tests on the machine do.
import collections, socket, sys
held = collections.deque()
most = int(sys.argv[1])
while True:
    one = socket.socket()
    try:
        one.bind(("127.0.0.1", 0))
        one.listen(64)
    except OSError:
        one.close()
    else:
        held.append(one)
    while len(held) > most:
        held.popleft().close()
