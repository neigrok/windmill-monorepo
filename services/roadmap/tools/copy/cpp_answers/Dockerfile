# The capture of the C++ server's answers (capture.py, through doors.py), as Ops · roadmap copy runs it on the host
# beside a scratch C++ server: Python's standard library alone, run as nobody, reading no environment variable or user
# site. The context is this folder:
#   docker build -t <tag> services/roadmap/tools/copy/cpp_answers
FROM python:3.12-slim@sha256:5b5fe805d367f8f5a359ded6ab2652b7f9a206453ee6ee789c0045ba6ec15016

COPY doors.py capture.py /cpp_answers/
USER 65534:65534
ENTRYPOINT ["python3", "-E", "-s", "/cpp_answers/capture.py"]
