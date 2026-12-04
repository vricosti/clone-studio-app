/**
 * The app's message asking for the compact look (`StagePanel.tsx`): the
 * page is a small tile in the web page bar. Accepted only inside a frame
 * and only from the window framing it (the app: `frame-ancestors` names no
 * one else); it changes the layout and nothing more. `null`: not this
 * message.
 */
export function sizeMessage(data: unknown, fromParent: boolean, embedded: boolean): boolean | null {
  if (!embedded || !fromParent || typeof data !== 'object' || data === null) return null;
  const m = data as {type?: unknown; mini?: unknown};
  return m.type === 'clone-studio:stage-size' && typeof m.mini === 'boolean' ? m.mini : null;
}
