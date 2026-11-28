# Docker & Container Compose

The repository has a `Dockerfile` and a `docker-compose.yml` (variants for NVIDIA, VAAPI and Tailscale are in `packaging/docker`) for `linux/amd64` and `linux/arm64`. Container images are not published with the releases yet, so build the image yourself (`docker build -t mbl .` from the repository root) and use `image: mbl` below.

## Basic `docker-compose.yml`

```yaml
services:
  mbl:
    image: ghcr.io/msorenss/mbl:latest
    container_name: mbl
    restart: unless-stopped
    ports:
      - "8420:8420"
    environment:
      - PUID=1000
      - PGID=1000
      - TZ=Europe/Stockholm
    volumes:
      - ./config:/config
      - /mnt/storage/movies:/media/movies:ro
      - /mnt/storage/tv:/media/tv:ro
      - /dev/shm:/tmp/transcode
```

## Intel QSV & VAAPI Hardware Acceleration

Pass the DRM render node into the container:

```yaml
    devices:
      - /dev/dri:/dev/dri
    group_add:
      - "44" # Video/render group ID on host
```

## NVIDIA NVENC Hardware Acceleration

Using NVIDIA Container Toolkit:

```yaml
    deploy:
      resources:
        reservations:
          devices:
            - driver: nvidia
              count: 1
              capabilities: [gpu, video]
```
