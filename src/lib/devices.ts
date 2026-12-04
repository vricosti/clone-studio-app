import {ordered} from './current.ts';

/** A device as the device lists give it (`AudioDevice` in api.ts). */
export interface ListedDevice {
  id: string;
  isDefault: boolean;
}

/**
 * The device in use first, then the system default, then the others in
 * the system's order (`currentFirst` in `current.ts`, the rule of every
 * list). `value` null: following the system default, which is then the
 * one in use.
 */
export function currentFirst<D extends ListedDevice>(devices: D[], value: string | null): D[] {
  return ordered(devices, [
    ['in-use', (d) => (value !== null ? d.id === value : d.isDefault)],
    ['default', (d) => d.isDefault],
  ]);
}
