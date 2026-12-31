FROM ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd

ARG VERSION=unknown
ARG SOURCE_COMMIT=unknown

LABEL org.opencontainers.image.title="Quesadilla" \
      org.opencontainers.image.description="Multilingual Matador community bot" \
      org.opencontainers.image.source="https://github.com/Hydr46605/Quesadilla" \
      org.opencontainers.image.licenses="MIT" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${SOURCE_COMMIT}"

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system quesadilla \
    && useradd --system --gid quesadilla --home-dir /var/lib/quesadilla --create-home quesadilla

COPY container/quesadilla /usr/local/bin/quesadilla

USER quesadilla
WORKDIR /var/lib/quesadilla

ENTRYPOINT ["/usr/local/bin/quesadilla"]
CMD ["--listen"]
