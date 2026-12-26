# Docker & Container Compose

The repository has a `Dockerfile` and a `docker-compose.yml`. **There is no ready-made image yet**, so you
build it yourself. The build compiles the whole server, which takes a long time and several GB of disk
on a small computer. Nobody has reported running MBL in Docker so far, and the build is not tested with
each release; the [packages](index.md) are the tried way to install MBL.

```bash
git clone https://github.com/msorenss/mbl.git
cd mbl
docker build -t mbl .
docker compose up -d
```

## The `docker-compose.yml`

```yaml
services:
  mbl:
    image: mbl:latest
    container_name: mbl
    restart: unless-stopped
    ports:
      - "8420:8420"
    environment:
      - PUID=1000
      - PGID=1000
      - TZ=Europe/Stockholm
    volumes:
      - ./data:/var/lib/mbl      # database, artwork, backups
      - ./config:/etc/mbl        # mbl.toml, optional
      - /mnt/storage/movies:/media/movies:ro
      - /mnt/storage/tv:/media/tv:ro
```

`PUID` and `PGID` are the user and group MBL runs as; they need to be able to read the media folders.
Keep `./data` when you replace the container: everything MBL knows is in it.

mDNS, DLNA and the search for HDHomeRun tuners use broadcasts that do not reach a container on
Docker's own network. Use `network_mode: host` (Linux) instead of `ports` if you need them.

## Intel QSV & VAAPI Hardware Acceleration

Using the graphics card from a container has not been tried yet, neither this way nor with NVIDIA below. If the
self-test under **Administration → Hardware & transcoding** does not find the card, please
[tell us](https://github.com/msorenss/mbl/discussions).

Pass the DRM render node into the container, and give MBL the group that owns it. Look the number up on
the host, since it differs between systems:

```bash
stat -c '%g' /dev/dri/renderD128
```

```yaml
    devices:
      - /dev/dri:/dev/dri
    group_add:
      - "992" # the number from the command above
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

## Other files

`packaging/docker` has further Dockerfiles, for example for NVIDIA and VAAPI. They do not compile anything:
they copy a finished `mbl-server` from `dist/<architecture>/`. `docker-compose.tailscale.yml` there runs MBL beside a Tailscale
container; change its `image` to the one you built.
