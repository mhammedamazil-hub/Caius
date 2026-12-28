# The daemon and the terminal app. Mount a folder at /data to keep chats and settings.
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates git && rm -rf /var/lib/apt/lists/* \
  && useradd --create-home --uid 10001 caius && install -d -o caius /data
COPY --chmod=755 caius caiusd /usr/local/bin/
USER caius
ENV CAIUS_HOME=/data
VOLUME /data
ENTRYPOINT ["caius"]
