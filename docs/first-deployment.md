# Deploy your first app

Use a public, digest-pinned Nginx image to verify that DEEPLOi can start a container, check its readiness, and promote it. The example uses Docker and works without a GitHub connection or registry credentials.

## Try the Nginx sample

In a workspace with no active deployments, choose **Overview → Try a sample
app**. Review the pinned image, port `8080`, and readiness path `/`. Select
**Import sample app**, then **Queue sample deployment**. Once it is Ready,
select **Promote**. The Active release displays **Open sample app** and the
address on the Docker host. Open it from a device that can reach that host.

The [public demo](https://deplj-demo.k14net.org) offers the same review with
simulated readiness and promotion.

## Use your own source

Choose **Overview → Start deployment** when you're starting from a workspace
with no active deployments. The guide opens the source import, then keeps your
chosen environment selected while you configure variables and readiness.
For a GitHub Docker source, use **Use branch head** when reviewing the release
to fill in the commit SHA. Review the SHA before queueing. For Kubernetes,
continue to the application planner with the assigned cluster and namespace.

### Check the destination

Sign in after [installing DEEPLOi](self-hosting.md). Open **Destinations** and check that Docker is available. If you installed the bundled stack, start **Local Docker Engine** if it is stopped. For a remote Docker host, test the connection before deploying. [Runtime placement](runtime-placement.md)

### Import a pinned image manually

1. Open **Applications → Deploy application → Container image**.
2. Enter `First deployment` as the project name and paste this reference into **OCI image with sha256 digest**.

   ```text
   docker.io/nginxinc/nginx-unprivileged@sha256:b5047b9b76845eac124358373c6852377c52e4b05834a47647e955dd91cb8f1e
   ```

3. Continue to **Runtime strategy**. Keep **Container image** selected and set **Container port** to `8080`.
4. Continue and keep the **Production** environment. On **Review import**, verify the image and port, then select **Import source**.

### Set the health check

Open the source’s **Environments** tab. Under **Production → Readiness settings**, set **Health check path** to `/` and select **Save readiness**. The welcome page responds at `/` in this image.

If you’re using a remote Docker host, also open **Configure placement** for Production and select that host as the **Docker destination**.

### Queue and promote the release

1. Open the source’s **Releases** tab and select **Queue release**. Choose **Production**. DEEPLOi fills the image digest from the source.
2. Select **Queue release** in the dialog and follow the run. When it reaches **Ready**, select **Promote** and wait for **Active**.
3. Open **Deployments** and inspect the active deployment. Under **Services**, find the published host address and port for the Nginx service. Open the endpoint from a machine that can reach it. If the deployment binds to loopback, run the request on the Docker host. Replace the example port with the one shown.

   ```sh
   curl --fail http://127.0.0.1:22000/
   ```

The response contains the Nginx welcome page. If the run fails, open the failed stage in **Releases** and read its build or readiness output. If the deployment is active and the endpoint is unreachable, check the bind address and port in **Deployments**. [Release execution](release-execution.md)

When you’re finished, open the test source’s **Settings → Request project cleanup** to remove its deployment and source.

To deploy your own repository, configure a Compose or Dockerfile source and set the service’s listening port and readiness path. [Deploy applications](deploying-applications.md)
