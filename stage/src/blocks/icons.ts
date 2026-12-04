/****************************************************************************
**
** Copyright (C) 2026 Vince Ricosti
** Contact: https://github.com/vricosti/clone-studio-app
**
** This file is part of Clone Studio.
**
** $CS_BEGIN_LICENSE:AGPL$
** Commercial License Usage
** Licensees holding a valid commercial Clone Studio license may use this
** file in accordance with the commercial license agreement provided with
** the Software or, alternatively, in accordance with the terms contained
** in a written agreement between you and the copyright holder. For
** licensing terms and conditions see the file COMMERCIAL.md.
**
** GNU Affero General Public License Usage
** Alternatively, this file may be used under the terms of the GNU Affero
** General Public License version 3 as published by the Free Software
** Foundation and appearing in the file LICENSE included in the packaging
** of this file. Please review the following information to ensure the
** GNU Affero General Public License version 3 requirements will be met:
** https://www.gnu.org/licenses/agpl-3.0.html.
**
** SPDX-License-Identifier: AGPL-3.0-only OR LicenseRef-CloneStudio-Commercial
** $CS_END_LICENSE$
**
****************************************************************************/

/**
 * Line icons a node may name (`choice` options' `icon`), drawn as inline
 * SVG in the style of the app's `src/components/Icon.tsx`: 24×24, stroke
 * 1.8, round caps and joins. An unknown name draws nothing; no emoji, so
 * every system shows the same thing.
 *
 * A provider's icon is chosen by the server alone (`cs_server::brains::icon`).
 * The desktop window draws the provider icons from its own copy of these
 * paths (`src/components/BrainIcon.tsx`): change both together.
 */
const PATHS: Record<string, string> = {
  // The project's own drawings, not the vendors' artwork: the local model
  // (`chip`), a custom endpoint (`endpoint`), Google's Gemini API (`gemini`,
  // a four-pointed star with concave sides, filled), the Antigravity CLI
  // (`antigravity`, an arch leaving a short baseline), opencode (`opencode`,
  // a terminal frame and its prompt) and GitHub Copilot CLI (`copilot`, a
  // rounded head wearing goggles).
  chip: 'M6 6h12v12H6zM9 9h6v6H9zM9 3v3M15 3v3M9 18v3M15 18v3M3 9h3M3 15h3M18 9h3M18 15h3',
  endpoint: 'M8 5H4v14h4M16 5h4v14h-4M8 12h8M10 9l-3 3 3 3M14 9l3 3-3 3',
  gemini: 'M12 2C12 7.5 16.5 12 22 12C16.5 12 12 16.5 12 22C12 16.5 7.5 12 2 12C7.5 12 12 7.5 12 2Z',
  antigravity: 'M4.5 17C6 9 8.5 3.5 12 3.5S18 9 19.5 17M8.5 20.5h7',
  opencode: 'M5.5 4.5h13A1.5 1.5 0 0 1 20 6v12a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 18V6a1.5 1.5 0 0 1 1.5-1.5zM8 9.5l3 2.5-3 2.5M13 14.5h3',
  copilot: 'M8 4.5h8a4.5 4.5 0 0 1 4.5 4.5v6a4.5 4.5 0 0 1-4.5 4.5H8A4.5 4.5 0 0 1 3.5 15V9A4.5 4.5 0 0 1 8 4.5zM7.5 9.5H10a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H7.5a1 1 0 0 1-1-1v-1.5a1 1 0 0 1 1-1zM14 9.5h2.5a1 1 0 0 1 1 1V12a1 1 0 0 1-1 1H14a1 1 0 0 1-1-1v-1.5a1 1 0 0 1 1-1zM11 11h2M10 16.5h4',
  dialogue: 'M4 5h16v11H10l-5 4v-4H4zM8 9h8M8 12h5',
  // Provider marks from Lobe Icons (MIT, see public/licenses/lobe-icons.txt).
  claude: 'M4.709 15.955l4.72-2.647.08-.23-.08-.128H9.2l-.79-.048-2.698-.073-2.339-.097-2.266-.122-.571-.121L0 11.784l.055-.352.48-.321.686.06 1.52.103 2.278.158 1.652.097 2.449.255h.389l.055-.157-.134-.098-.103-.097-2.358-1.596-2.552-1.688-1.336-.972-.724-.491-.364-.462-.158-1.008.656-.722.881.06.225.061.893.686 1.908 1.476 2.491 1.833.365.304.145-.103.019-.073-.164-.274-1.355-2.446-1.446-2.49-.644-1.032-.17-.619a2.97 2.97 0 01-.104-.729L6.283.134 6.696 0l.996.134.42.364.62 1.414 1.002 2.229 1.555 3.03.456.898.243.832.091.255h.158V9.01l.128-1.706.237-2.095.23-2.695.08-.76.376-.91.747-.492.584.28.48.685-.067.444-.286 1.851-.559 2.903-.364 1.942h.212l.243-.242.985-1.306 1.652-2.064.73-.82.85-.904.547-.431h1.033l.76 1.129-.34 1.166-1.064 1.347-.881 1.142-1.264 1.7-.79 1.36.073.11.188-.02 2.856-.606 1.543-.28 1.841-.315.833.388.091.395-.328.807-1.969.486-2.309.462-3.439.813-.042.03.049.061 1.549.146.662.036h1.622l3.02.225.79.522.474.638-.079.485-1.215.62-1.64-.389-3.829-.91-1.312-.329h-.182v.11l1.093 1.068 2.006 1.81 2.509 2.33.127.578-.322.455-.34-.049-2.205-1.657-.851-.747-1.926-1.62h-.128v.17l.444.649 2.345 3.521.122 1.08-.17.353-.608.213-.668-.122-1.374-1.925-1.415-2.167-1.143-1.943-.14.08-.674 7.254-.316.37-.729.28-.607-.461-.322-.747.322-1.476.389-1.924.315-1.53.286-1.9.17-.632-.012-.042-.14.018-1.434 1.967-2.18 2.945-1.726 1.845-.414.164-.717-.37.067-.662.401-.589 2.388-3.036 1.44-1.882.93-1.086-.006-.158h-.055L4.132 18.56l-1.13.146-.487-.456.061-.746.231-.243 1.908-1.312-.006.006z',
  chatgpt: 'M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z',
  grok: 'M9.27 15.29l7.978-5.897c.391-.29.95-.177 1.137.272.98 2.369.542 5.215-1.41 7.169-1.951 1.954-4.667 2.382-7.149 1.406l-2.711 1.257c3.889 2.661 8.611 2.003 11.562-.953 2.341-2.344 3.066-5.539 2.388-8.42l.006.007c-.983-4.232.242-5.924 2.75-9.383.06-.082.12-.164.179-.248l-3.301 3.305v-.01L9.267 15.292M7.623 16.723c-2.792-2.67-2.31-6.801.071-9.184 1.761-1.763 4.647-2.483 7.166-1.425l2.705-1.25a7.808 7.808 0 00-1.829-1A8.975 8.975 0 005.984 5.83c-2.533 2.536-3.33 6.436-1.962 9.764 1.022 2.487-.653 4.246-2.34 6.022-.599.63-1.199 1.259-1.682 1.925l7.62-6.815',
  book: 'M4 5.5A1.5 1.5 0 0 1 5.5 4H11v15.5H5.5A1.5 1.5 0 0 0 4 21zM20 5.5A1.5 1.5 0 0 0 18.5 4H13v15.5h5.5A1.5 1.5 0 0 1 20 21z',
  mic: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3',
  video: 'M3.5 6.5h17v11h-17zM10.5 9.5v5l4-2.5z',
  file: 'M6 3.5h8l4 4v13H6zM14 3.5v4h4',
  voice:
    'M9.5 4a4 4 0 1 0 0 8 4 4 0 0 0 0-8zM3 20a6.5 6.5 0 0 1 13 0M17.5 7.5a3.5 3.5 0 0 1 0 5M20 5a7 7 0 0 1 0 10',
  wave: 'M4 10v4M8 7v10M12 4v16M16 8v8M20 10.5v3',
  model: 'M12 3.5 3.5 8l8.5 4.5L20.5 8zM3.5 12l8.5 4.5 8.5-4.5M3.5 16l8.5 4.5 8.5-4.5',
  settings: 'M4 7h10M18 7h2M4 17h4M12 17h8M16 5v4M10 15v4',
  trash: 'M5 7h14M10 7V4.5h4V7M7 7l1 12.5h8L17 7M10.5 11v5M13.5 11v5',
  download: 'M12 4v11M7 10.5l5 5 5-5M5 20h14',
  play: 'M8 5.5v13l10.5-6.5z',
  stop: 'M7 7h10v10H7z',
  check: 'M5 12.5l4.5 4.5L19 7.5',
  warning: 'M12 4 2.5 20h19zM12 10v4.5M12 17.5v.5',
  info: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v5.5M12 7.5v.5',
  close: 'M6.5 6.5l11 11M17.5 6.5l-11 11',
  globe:
    'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM3 12h18M12 3c2.5 2.5 3.5 5.5 3.5 9s-1 6.5-3.5 9c-2.5-2.5-3.5-5.5-3.5-9s1-6.5 3.5-9z',
  pencil: 'M4 20h4L19 9l-4-4L4 16zM13 7l4 4',
  scissors:
    'M6 3.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM6 15.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5zM8 8l12 12M8 16 20 4',
  /** Cleaning a recording. */
  sparkle: 'M12 4l1.8 5.2L19 11l-5.2 1.8L12 18l-1.8-5.2L5 11l5.2-1.8zM18.5 3.5v3M17 5h3',
  /** Fast (a model, a voice). */
  bolt: 'M13 3 5 13.5h6L10 21l8-10.5h-6z',
  /** Slower, but more faithful. */
  clock: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 7.5V12l3 2',
  plus: 'M12 5v14M5 12h14',
  /** Lips: speech synthesis (the same path as the app's `Icon.tsx`). */
  mouth:
    'M3 12.5c2.5-3 4.8-5 7-4.6.8.2 1.3.9 2 .9s1.2-.7 2-.9c2.2-.4 4.5 1.6 7 4.6M3 12.5c3 4.2 6 5.8 9 5.8s6-1.6 9-5.8M3 12.5c3 .7 6 1 9 1s6-.3 9-1',
  /** An ear: speech recognition (the same path as the app's `Icon.tsx`). */
  ear: 'M5.5 9.5a6.5 6.5 0 0 1 13 0c0 3.3-2.6 4.4-3.3 7-.6 2.2-2 3.5-4.2 3.5-1.7 0-2.9-.9-3.4-2.2M9.3 9.8a2.9 2.9 0 0 1 5.8-.3c0 1.8-1.8 2.3-1.8 4',
  /** Two hemispheres seen from above: the assistant's brain (language models). */
  brain:
    'M12 5v14.5M12 5a2.8 2.8 0 0 0-5.2-.8A3 3 0 0 0 4.3 8.3a3 3 0 0 0-.3 4.9 3 3 0 0 0 2.2 4.6A2.9 2.9 0 0 0 12 19.5M12 5a2.8 2.8 0 0 1 5.2-.8 3 3 0 0 1 2.5 4.1 3 3 0 0 1 .3 4.9 3 3 0 0 1-2.2 4.6 2.9 2.9 0 0 1-5.8 1.7M7.5 9.5c1.2 0 2 .7 2 1.8M16.5 9.5c-1.2 0-2 .7-2 1.8M7.8 15c.9-.6 1.9-.6 2.7 0M16.2 15c-.9-.6-1.9-.6-2.7 0',
  // The file browser's own (not offered to scenes by the server).
  folder: 'M3.5 6.5a1.5 1.5 0 0 1 1.5-1.5h4.5l2 2.5H19a1.5 1.5 0 0 1 1.5 1.5v8.5A1.5 1.5 0 0 1 19 19H5a1.5 1.5 0 0 1-1.5-1.5z',
  home: 'M4 11 12 4.5l8 6.5M6 9.5V19.5h12V9.5M10 19.5v-5h4v5',
  desktop: 'M3.5 5h17v11h-17zM9 20h6M12 16v4',
  documents: 'M6 3.5h8l4 4v13H6zM14 3.5v4h4M9 12h6M9 15.5h6',
  music: 'M9 17.5V5.5l10-2v12M9 17.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0zM19 15.5a2.5 2.5 0 1 1-5 0 2.5 2.5 0 0 1 5 0z',
  volume: 'M3.5 8h17v8h-17zM7 12h.5M11 12h6',
  up: 'M12 19V6M6.5 11.5 12 6l5.5 5.5',
  back: 'M19 12H6M11.5 6.5 6 12l5.5 5.5',
  forward: 'M5 12h13M12.5 6.5 18 12l-5.5 5.5',
  image: 'M4 5.5h16v13H4zM4 15.5l4.5-4.5 4 4 2.5-2.5 5 5M15 9.5a1 1 0 1 0 0-.01',
  link: 'M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1',
};

/** Other names the server may use for the same icon. */
const ALIASES: Record<string, string> = {
  read: 'book',
  speak: 'mic',
  microphone: 'mic',
  youtube: 'video',
  audio: 'wave',
  original: 'wave',
  clean: 'sparkle',
  fast: 'bolt',
  slow: 'clock',
  language: 'globe',
  edit: 'pencil',
  delete: 'trash',
  install: 'download',
  alert: 'warning',
  models: 'model',
  voices: 'voice',
  downloads: 'download',
  movies: 'video',
};

const FILLED = new Set(['play', 'stop', 'claude', 'chatgpt', 'grok', 'gemini']);
const SVG = 'http://www.w3.org/2000/svg';

export const hasIcon = (name: unknown): name is string =>
  typeof name === 'string' && (name in PATHS || (name in ALIASES && ALIASES[name] in PATHS));

/**
 * An icon's path in the 24×24 grid and whether it is filled (else stroked
 * at 1.8), for a drawing made elsewhere than in an `svg` (the presence's
 * canvas); null for a name not in the set.
 */
export function iconShape(name: unknown): {d: string; filled: boolean} | null {
  if (!hasIcon(name)) return null;
  const key = name in PATHS ? name : ALIASES[name];
  return {d: PATHS[key], filled: FILLED.has(key)};
}

/** An icon element, or null for a name not in the set. */
export function icon(name: unknown, size = 24): SVGSVGElement | null {
  if (!hasIcon(name)) return null;
  const key = name in PATHS ? name : ALIASES[name];
  const svg = document.createElementNS(SVG, 'svg');
  const filled = FILLED.has(key);
  for (const [k, v] of Object.entries({
    class: 'icon',
    width: String(size),
    height: String(size),
    viewBox: '0 0 24 24',
    'aria-hidden': 'true',
    fill: filled ? 'currentColor' : 'none',
    stroke: filled ? 'none' : 'currentColor',
    'fill-rule': 'evenodd',
    'stroke-width': '1.8',
    'stroke-linecap': 'round',
    'stroke-linejoin': 'round',
  }))
    svg.setAttribute(k, v);
  const path = document.createElementNS(SVG, 'path');
  path.setAttribute('d', PATHS[key]);
  svg.append(path);
  return svg;
}
