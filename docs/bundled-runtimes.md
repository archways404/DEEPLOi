# Bundled Docker and k3s preview

The [bundled Compose stack](../compose.bundled.yaml) starts DEPLj with its own Docker daemon and single-node k3s cluster. It needs a Docker host with Compose and support for privileged Linux containers. The stack downloads the engine and cluster images on first use. It uses separate data volumes from the standard Connect stack.

## Start the stack

From the repository root, build the local DEPLj image and generate installation credentials.

```sh
docker build -t deplj:bundled-local .
(umask 077; openssl rand -base64 32 > deplj_master_key)
(umask 077; openssl rand -hex 32 > deplj_setup_token)
DEPLJ_IMAGE=deplj:bundled-local docker compose -f compose.bundled.yaml up -d
```

Open `http://localhost:8080` and claim the owner account using the value in `deplj_setup_token`. For a different console port, set both `DEPLJ_PUBLISH_PORT` and `DEPLJ_PUBLIC_URL`. The console and Docker workload ports 22000–22049 bind to loopback by default.

## Operate the runtimes

Open **Destinations → Bundled runtimes** to start or stop either engine. Local Docker uses the bundled daemon automatically. For Kubernetes, use **Connect bundled k3s** once the container is running. DEPLj reads the internal kubeconfig, encrypts the credential, and tests the connection. Create a dedicated namespace for each application before applying a plan.

Stopping a runtime interrupts its workloads. The Docker and k3s data volumes survive stops, restarts, and a regular `docker compose down`. Docker runs a separate workload inventory from the outer engine. k3s is a single-node cluster with an internal API endpoint.

## Host access

Use the stack on a Docker host you administer. The engines run in privileged service containers. The runtime controller mounts the outer Docker socket and uses it to start or stop the two labeled Compose services. DEPLj itself connects to the bundled Docker socket and the private k3s endpoint. The standard [Connect stack](self-hosting.md) remains available for an existing engine or cluster.
