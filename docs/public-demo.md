# Host a public DEPLj demo

The public demo opens the DEPLj console with a sample Docker environment, Kubernetes cluster, and release history. Visitors can inspect workload health and sample logs, simulate a release promotion or failure, and render a Kubernetes plan and simulate its rollout. Each visitor starts with the same sample data and keeps their simulation on the current page.

## Deploy with Docker Compose

Download [compose.demo.yaml](../compose.demo.yaml) and put it on a Docker host. The stack defaults to `ghcr.io/archways404/deplj:main`. For a private package, configure registry access as described in the [self-hosting guide](self-hosting.md#choose-an-image).

```sh
export DEPLJ_DEMO_PUBLIC_URL=https://demo.example.com
docker compose -f compose.demo.yaml up -d --pull always
```

Point the HTTPS reverse proxy at `http://127.0.0.1:8081`. If the proxy runs on another host, set `DEPLJ_DEMO_BIND_ADDRESS` to the Docker host's address on the proxy network and restrict the published port to the proxy. With Portainer on a Docker Standalone endpoint, paste the same Compose file into a stack and set its variables in the stack editor.

| Stack variable | Default | Purpose |
| --- | --- | --- |
| `DEPLJ_DEMO_IMAGE` | `ghcr.io/archways404/deplj:main` | Image tag or digest. Set a local image tag to test before publishing. |
| `DEPLJ_DEMO_PUBLIC_URL` | `http://localhost:8081` | URL visitors use to open the demo. |
| `DEPLJ_DEMO_BIND_ADDRESS` | `127.0.0.1` | Host interface that exposes the console to the proxy. |
| `DEPLJ_DEMO_PORT` | `8081` | Host port that forwards to container port `8080`. |

## Run the demo locally

From the repository root, start the published image and open `http://localhost:8081`.

```sh
docker compose -f compose.demo.yaml up -d
```

To test the current checkout, build a local image first.

```sh
docker build -t deplj:demo .
DEPLJ_DEMO_IMAGE=deplj:demo docker compose -f compose.demo.yaml up -d --pull never
```

## What runs in public mode

`DEPLJ_PUBLIC_DEMO=true` starts with a fresh, temporary SQLite database seeded with sample data and an in-memory key. The server exposes sample reads and local plan rendering. Setup, credential management, webhooks, and deployment endpoints are absent from its API. Simulated promotion and rollout execute in the browser, and host metrics and traffic come from sample data. The worker stays off.

The stack runs as a non-root user on a read-only filesystem with temporary mounts. It needs the application image and a network path from the proxy. Use this stack for public visitors and use [DEPLj Connect](self-hosting.md) for your real infrastructure.

To remove the demo, run `docker compose -f compose.demo.yaml down`. Restarting it starts a fresh sample database.
