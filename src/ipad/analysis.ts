// Upstream's analysis queue with one addition: the engine knows which tracks are still waiting, so it carries
// on while iPadOS keeps the page asleep. The page's own queue stays in charge of everything a person sees.
import { useEffect, useRef } from "react";
import type { QueueItem } from "../lib/queue";
import { useAnalysis as upstreamAnalysis } from "../store/useAnalysis";
import { usePreferences } from "../store/usePreferences";
import { tellWaiting } from "./away";

export * from "../store/useAnalysis";

export const useAnalysis: typeof upstreamAnalysis = (onAnalysed, onDrained, preferences, held = false) => {
  const analysis = upstreamAnalysis(onAnalysed, onDrained, preferences, held);
  const { analysis: stored, view } = usePreferences();
  const { mode, concurrentTracks, writeKeyTag } = preferences ?? stored;
  const { pending, cancelling } = analysis.state;
  const known = useRef<readonly QueueItem[]>([]);

  useEffect(() => {
    const stopped = held || cancelling;
    const waiting = stopped ? [] : pending;
    // The engine drops a track from its own list when the page asks for it, so a list that only got shorter
    // from the front is no news. Sending thousands of tracks after each one would be slow.
    const before = known.current.length - waiting.length;
    const news = stopped ? before > 0 : waiting.some((item, i) => item !== known.current[before + i]);
    if (!news) return;
    known.current = waiting;
    tellWaiting(waiting.map((item) => ({
      trackId: item.id,
      mode: item.analysis?.mode ?? mode,
      settings: item.analysis,
      keyTag: writeKeyTag ? view.keyDisplay : undefined,
      keyDisplay: view.keyDisplay === "alphanumeric" ? view.keyDisplay : undefined,
    })), concurrentTracks);
  }, [pending, cancelling, held, mode, concurrentTracks, writeKeyTag, view.keyDisplay]);

  return analysis;
};
