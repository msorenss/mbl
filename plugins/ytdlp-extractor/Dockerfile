# MBL plugin: yt-dlp extractor, as a container you build and run yourself. (MBL can also run it
# without Docker: Administration -> Plugins -> Enable YouTube.)
#   docker compose up -d --build        (see README.md)
# yt-dlp needs a JavaScript runtime for YouTube; Deno is copied from its official image.
ARG DENO_IMAGE=denoland/deno:bin
FROM ${DENO_IMAGE} AS deno

FROM python:3.12-slim
COPY --from=deno /deno /usr/local/bin/deno
# Rebuild the image now and then (docker compose build --pull --no-cache) to get a current yt-dlp;
# YouTube changes often.
# bgutil-ytdlp-pot-provider lets yt-dlp ask the pot-provider container for PO tokens.
RUN pip install --no-cache-dir --upgrade "yt-dlp[default]" bgutil-ytdlp-pot-provider \
 && useradd --system --uid 10001 --home /app mbl
WORKDIR /app
COPY server.py mbl-plugin.toml ./
USER mbl
ENV PORT=8790 BIND=0.0.0.0
EXPOSE 8790
HEALTHCHECK --interval=60s --timeout=5s CMD python -c "import urllib.request;urllib.request.urlopen('http://127.0.0.1:8790/healthz',timeout=3)"
CMD ["python", "-u", "server.py"]
