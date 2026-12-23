# The pulls of a copy (pull.py) as Ops · roadmap copy runs them on the host, beside a C++ server over the run's restore:
# Python's standard library alone, run as nobody. The context is this folder:
#   docker build -t windmill-copy-pull tools/products-copy/old_server
FROM python:3.12-slim@sha256:5b5fe805d367f8f5a359ded6ab2652b7f9a206453ee6ee789c0045ba6ec15016

COPY pull.py /pull.py
USER 65534:65534
ENTRYPOINT ["python3", "-E", "-s", "/pull.py"]
