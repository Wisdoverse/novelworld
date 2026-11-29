import type { WorldAction } from '@/shared/types';
import { worldSourceStoragePrefix } from './worldSourceStorage';

export const worldTurnPendingStoragePrefix = 'novelworld:pending-world-turn:';

export function worldTurnPendingStorageKey(userId: string, novelId: string) {
  return `${worldTurnPendingStoragePrefix}${userId}:${novelId}`;
}

export interface PendingWorldTurnRequest {
  action: WorldAction;
  idempotencyKey: string;
  expectedTurnNumber: number;
  expectedSourceChapter?: number;
}

const maxStoredRequestLength = 4_096;
export const worldTurnRecoveryIntervalMs = 10_000;
const actionKinds: WorldAction['kind'][] = [
  'travel',
  'investigate',
  'converse',
  'ally',
  'oppose',
  'advance_thread',
  'resolve_thread',
  'pursue_goal',
];

export function isPendingWorldTurnRequest(value: unknown): value is PendingWorldTurnRequest {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return false;
  const request = value as Record<string, unknown>;
  if ((Object.keys(request).length !== 3 && Object.keys(request).length !== 4)
    || typeof request.idempotencyKey !== 'string'
    || !/^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i
      .test(request.idempotencyKey)
    || typeof request.expectedTurnNumber !== 'number'
    || !Number.isSafeInteger(request.expectedTurnNumber)
    || request.expectedTurnNumber < 0
    || (request.expectedSourceChapter !== undefined
      && (!Number.isSafeInteger(request.expectedSourceChapter) || Number(request.expectedSourceChapter) < 1))
    || !request.action
    || typeof request.action !== 'object'
    || Array.isArray(request.action)) return false;

  const action = request.action as Record<string, unknown>;
  const targetValid = action.target_id === null || (
    typeof action.target_id === 'string'
    && action.target_id.length > 0
    && [...action.target_id].length <= 200
    && action.target_id.trim() === action.target_id
    && !/[\u0000-\u001f\u007f]/.test(action.target_id)
  );
  return Object.keys(action).length === 3
    && typeof action.kind === 'string'
    && actionKinds.includes(action.kind as WorldAction['kind'])
    && targetValid
    && typeof action.intent === 'string'
    && action.intent.trim() === action.intent
    && action.intent.length > 0
    && [...action.intent].length <= 500
    && !/[\u0000-\u0008\u000b\u000c\u000e-\u001f\u007f]/.test(action.intent);
}

export function readPendingWorldTurnRequest(userId: string, novelId: string): PendingWorldTurnRequest | null {
  try {
    const stored = window.sessionStorage.getItem(worldTurnPendingStorageKey(userId, novelId));
    if (!stored) return null;
    if (stored.length <= maxStoredRequestLength) {
      const parsed: unknown = JSON.parse(stored);
      if (isPendingWorldTurnRequest(parsed)) return parsed;
    }
  } catch {
    // Invalid or inaccessible storage is treated as absent.
  }
  removeWorldTurnPendingRequest(userId, novelId);
  return null;
}

export function storePendingWorldTurnRequest(userId: string, novelId: string, request: PendingWorldTurnRequest) {
  try {
    window.sessionStorage.setItem(
      worldTurnPendingStorageKey(userId, novelId),
      JSON.stringify(request),
    );
  } catch {
    // The caller keeps an in-memory lock when storage is unavailable.
  }
}

export function removeWorldTurnPendingRequest(userId: string, novelId: string) {
  if (typeof window === 'undefined') return;
  try {
    window.sessionStorage.removeItem(worldTurnPendingStorageKey(userId, novelId));
  } catch {
    // Restricted storage must not block a successful lifecycle transition.
  }
}

export function clearWorldTurnPendingRequests(keepUserId?: string) {
  if (typeof window === 'undefined') return;
  try {
    const prefixes = [worldTurnPendingStoragePrefix, worldSourceStoragePrefix];
    const keys = Array.from(
      { length: window.sessionStorage.length },
      (_, index) => window.sessionStorage.key(index),
    ).filter((key): key is string => Boolean(
      key && prefixes.some(prefix => key.startsWith(prefix)
        && (!keepUserId || !key.startsWith(`${prefix}${keepUserId}:`))),
    ));
    keys.forEach(key => window.sessionStorage.removeItem(key));
  } catch {
    // Restricted storage must not block an authentication transition.
  }
}
