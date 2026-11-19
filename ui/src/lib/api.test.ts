import { describe, expect, it, vi, beforeEach } from 'vitest';

const invokeMock = vi.fn();
const listenMock = vi.fn();

vi.mock('@tauri-apps/api/core', () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock('@tauri-apps/api/event', () => ({
  listen: (...args: unknown[]) => listenMock(...args),
}));

import {
  activateService,
  addCustomService,
  appInfo,
  listServices,
  onServiceEvents,
  setModalOpen,
} from './api';

describe('ui api wrappers', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    listenMock.mockReset();
  });

  it('appInfo returns null when invoke throws outside Tauri', async () => {
    invokeMock.mockRejectedValueOnce(new Error('not in tauri'));
    expect(await appInfo()).toBeNull();
  });

  it('listServices returns summaries on success and [] on failure', async () => {
    const sample = [{ id: '1', name: 'Mail', state: 'active', active: true }];
    invokeMock.mockResolvedValueOnce(sample);
    expect(await listServices()).toEqual(sample);
    expect(invokeMock).toHaveBeenCalledWith('list_services');

    invokeMock.mockRejectedValueOnce(new Error('offline'));
    expect(await listServices()).toEqual([]);
  });

  it('addCustomService, activateService, and setModalOpen invoke expected commands', async () => {
    invokeMock.mockResolvedValueOnce('svc-1');
    expect(await addCustomService('Mail', 'https://mail.example')).toBe('svc-1');
    expect(invokeMock).toHaveBeenCalledWith('add_custom_service', {
      name: 'Mail',
      url: 'https://mail.example',
    });

    invokeMock.mockResolvedValueOnce(undefined);
    await activateService('svc-1');
    expect(invokeMock).toHaveBeenCalledWith('activate_service', { id: 'svc-1' });

    invokeMock.mockResolvedValueOnce(undefined);
    await setModalOpen(true);
    expect(invokeMock).toHaveBeenCalledWith('set_modal_open', { open: true });

    invokeMock.mockRejectedValueOnce(new Error('not in tauri'));
    await expect(setModalOpen(false)).resolves.toBeUndefined();
  });

  it('onServiceEvents subscribes to all three service events and detaches all on unlisten', async () => {
    const u1 = vi.fn();
    const u2 = vi.fn();
    const u3 = vi.fn();
    listenMock
      .mockResolvedValueOnce(u1)
      .mockResolvedValueOnce(u2)
      .mockResolvedValueOnce(u3);

    const onChange = vi.fn();
    const unlisten = await onServiceEvents(onChange);

    expect(listenMock).toHaveBeenNthCalledWith(1, 'service-added', onChange);
    expect(listenMock).toHaveBeenNthCalledWith(2, 'service-activated', onChange);
    expect(listenMock).toHaveBeenNthCalledWith(3, 'service-state-changed', onChange);

    unlisten();
    expect(u1).toHaveBeenCalledOnce();
    expect(u2).toHaveBeenCalledOnce();
    expect(u3).toHaveBeenCalledOnce();
  });
});
