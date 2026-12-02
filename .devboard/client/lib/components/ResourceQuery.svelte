<script lang="ts">
  import { createQuery } from "@tanstack/svelte-query";
  import { connection } from "../connection.svelte";
  import { applyFrames } from "../frames";
  import type { PlannedQuery } from "../poll-plan";
  import { queryKeyFor } from "../query-keys";
  import type { ReadGate } from "../read-gate";
  import { readResource, TransportError } from "../rest-transport";

  interface Props {
    resource: PlannedQuery;
    pageReads: ReadGate;
  }

  let { resource, pageReads }: Props = $props();

  /**
   * One mounted resource is one query. The plan states the key, the enabled
   * flag, and the cadence; two surfaces showing the resource share this one
   * observer, and two mounts of the same key share one in-flight request.
   */
  const query = createQuery(() => {
    const key = queryKeyFor(resource.command);
    return {
      queryKey: key ?? ["unplanned", resource.command.type],
      queryFn: async () => {
        try {
          // Every read the page issues for itself holds one of three origin
          // connections while it runs; the other three stay free for an
          // operator command and the bundle. Without the gate, the whole plan
          // mounted at once holds all six and an operator command queues behind
          // the page's own refreshes. A one-shot document a surface shows as it
          // opens queues ahead of those refreshes.
          const frames = await pageReads.run(() => readResource(resource.command), {
            priority: resource.interval === 0,
          });
          applyFrames(frames);
          connection.noticeTransportAnswer();
          return frames;
        } catch (error) {
          // A request that never reached the server is the connection's own
          // loss, not this resource's answer: the footer must say so.
          if (error instanceof TransportError && error.status === null) {
            connection.noticeTransportFailure();
          }
          // A read that never answered carries no frame for the store that
          // shows it, so the plan's own failure report is the only thing its
          // surface can display and its only way to stop waiting.
          resource.onFailure?.(error);
          throw error;
        }
      },
      enabled: key !== null && resource.enabled,
      refetchInterval: resource.interval > 0 ? resource.interval : false,
      refetchIntervalInBackground: false,
      staleTime: resource.interval > 0 ? resource.interval : Infinity,
    };
  });
  void query;
</script>
