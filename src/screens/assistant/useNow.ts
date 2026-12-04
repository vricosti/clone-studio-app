import {useEffect, useState} from 'react';

/** The current time (Unix ms), refreshed every `intervalMs` while `running`. */
export function useNow(intervalMs: number, running = true) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!running) return;
    setNow(Date.now());
    const id = window.setInterval(() => setNow(Date.now()), intervalMs);
    return () => window.clearInterval(id);
  }, [intervalMs, running]);
  return now;
}
