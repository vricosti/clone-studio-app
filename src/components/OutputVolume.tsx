import {useEffect, useId, useRef, useState} from 'react';
import {getOutputVolume, setOutputVolume} from '../lib/api';
import {errorMessage} from '../lib/format';
import {strings} from '../i18n';

export function OutputVolume() {
  const id = useId();
  const slider = useRef<HTMLInputElement>(null);
  const [value, setValue] = useState<number | null>(null);
  const [error, setError] = useState('');
  useEffect(() => {
    const input = slider.current!;
    let live = true;
    let editing = false;
    let revision = 0;
    const update = async (write?: number) => {
      const ticket = ++revision;
      try {
        const result = await (write === undefined ? getOutputVolume() : setOutputVolume(write));
        if (live && ticket === revision && !editing) {
          input.value = String(result);
          setValue(result);
          setError('');
        }
      } catch (e) {
        if (live && ticket === revision) { setError(errorMessage(e)); setValue(null); }
      }
    };
    const draft = () => { editing = true; setValue(input.valueAsNumber); };
    const commit = () => { editing = false; void update(input.valueAsNumber); };
    input.addEventListener('input', draft);
    input.addEventListener('change', commit);
    void update();
    const timer = window.setInterval(() => { if (!editing && !document.hidden) void update(); }, 2000);
    return () => {
      live = false;
      clearInterval(timer);
      input.removeEventListener('input', draft);
      input.removeEventListener('change', commit);
    };
  }, []);
  return <div className="field">
    <label htmlFor={id}>{strings.audio.systemVolume} <output>{value === null ? '—' : value + ' %'}</output></label>
    <input ref={slider} id={id} type="range" min={0} max={100} step={1} disabled={value === null}/>
    {error && <p role="status">{error}</p>}
  </div>;
}
