# Move an application from Portainer to DEEPLOi

Run the old and new deployments side by side while you verify the new copy.
Keep the Portainer stack, its original data, and its route available until you
have tested your recovery path.

## Review a stack

As an installation owner, open **Applications → Review Portainer stack**.
Paste a copy of the Compose YAML with literal credentials removed. Add the
names of variables already available on the target. For example, a small
web app could have this inventory:

```yaml
services:
  web:
    image: nginxinc/nginx-unprivileged:alpine
    ports:
      - "${WEB_PORT:-8080}:8080"
    volumes:
      - /srv/web/content:/usr/share/nginx/html:ro
```

The review lists the host port, the bind mount, and the variable reference.
Record the old host and public URL separately. The review reads the supplied
YAML. Included files, runtime images, and data on the original host need
their own inspection.

| Existing setting | Plan in DEEPLOi |
| --- | --- |
| Image tag or Dockerfile | Pin the image by digest or commit the build definition to the source repository. Use a digest for every Compose image DEEPLOi pulls. |
| Host port and ingress | Let DEEPLOi allocate the deployment port. Keep the existing hostname and TLS policy at your proxy until you're ready to switch its upstream. |
| Portainer variables and secrets | Set values in the target environment from your own private source of truth. Copy key names to the review and keep credentials out of Git and review inputs. |
| Host bind, shared external volume, or Docker socket | Review the supported Compose policy. Package static content into the image, or migrate state into supported named volumes. Keep stacks that require host-level mounts on their existing deployment path. |
| App-owned database or uploads | Back up and restore separately. Record the engine version and verify that the target can read the restored data. |

## Verify a parallel deployment

1. Save the original Compose file, environment, routing configuration, and a
   fresh backup of the application data. For a database, use its supported
   backup method and prove you can restore it. Record any time when writes
   must pause for the final copy.
2. Commit the adapted stack to the repository. In DEEPLOi, add it as a Compose
   source, select the service and its container port, and import the target
   environment's variables. Use a separate target data volume. For the
   example above, a small Dockerfile can copy the static content into the
   image instead of mounting the original directory.
3. Deploy to a test environment and confirm readiness, logs, service-to-service
   connectivity, and a representative application action. For a stateful app,
   test against a copy of the production data. Check any health URLs, uploads,
   background jobs, and redirects that depend on the production hostname.
4. To cut over a stateful app, pause writes and take the final backup or
   allow replication to catch up. Restore the final state to the target, then
   promote the new release. Switch your proxy upstream and check the existing
   public HTTPS URL from a client. Keep the old copy stopped or read-only
   whenever starting it would create another writer.

## Roll back a cutover

For a stateless migration, point your proxy back at the original stack and
verify the public URL. For a stateful app, pause writes first and account
for any data written after cutover. Use the application's restore or
replication procedure to reconcile that data before returning traffic.
DEEPLOi release rollback changes runtime and routing state. Application data
recovery follows the application's own procedure.

See the [Docker and Compose guide](deploying-applications.md#docker-and-compose)
and [route readiness checks](deploying-applications.md#routes-and-observability).
