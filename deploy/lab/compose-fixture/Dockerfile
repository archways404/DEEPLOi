# syntax=docker/dockerfile:1
FROM python:3.13-alpine

RUN addgroup -S deplj && adduser -S -G deplj -u 10001 deplj
WORKDIR /app
COPY server.py worker.py ./
RUN --mount=type=secret,id=BUILD_MARKER \
    test -s /run/secrets/BUILD_MARKER && \
    echo "fixture-build=$(cat /run/secrets/BUILD_MARKER)"

USER 10001:10001
EXPOSE 8080
CMD ["python", "server.py"]
