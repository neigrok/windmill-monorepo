// @ts-check
// layer: domain
// file: coach/run.js
import { Id } from '../../../../platform/domain-kit/entities.js';
import { jcs } from '../../../../platform/domain-kit/core/jcs.js';
import { registry } from '../../registry.js';
import { GymRules } from '../gymRules.js';
import { Conversation } from './conversation.js';
export const run = (id) => ({ id: new Id(id), text: jcs(registry.type('message')), rules: GymRules, Conversation });
