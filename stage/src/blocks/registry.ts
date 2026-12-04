/** Catalogue version 1: one renderer per block type. */
import type {NodeType} from '../protocol';
import {button, choice, confirm, list} from './actions';
import {custom} from './custom';
import {files} from './files';
import {image} from './image';
import {form, input, settings} from './inputs';
import {card, divider, heading, notice, presenceSlot, stack, text} from './layout';
import {player, progress, range, recorder, transcript} from './media';
import type {BlockFactory} from './types';


export const BLOCKS: Record<NodeType, BlockFactory<any>> = {
  stack,
  card,
  heading,
  text,
  divider,
  presence: presenceSlot,
  list,
  choice,
  button,
  confirm,
  input,
  form,
  progress,
  notice,
  recorder,
  player,
  range,
  transcript,
  settings,
  custom,
  files,
  image,
};
