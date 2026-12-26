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
  addService,
  appInfo,
  chooseDownloadFolder,
  getDiagnostics,
  getDnd,
  getServiceSettings,
  addWorkspace,
  listWorkspaces,
  updateWorkspace,
  moveServiceToWorkspace,
  switchWorkspace,
  updateServiceBadge,
  listPermissionPrompts,
  listRecipes,
  listServices,
  onBrowserProcessExited,
  onM3Events,
  onServiceEvents,
  quitApp,
  reloadService,
  resetServicePermissions,
  respondPermissionPrompt,
  setDnd,
  setModalOpen,
  setTopInset,
  waitUnresponsiveService,
  simulateToastClick,
  listInbox,
  openInboxEntry,
  dismissInboxEntry,
  clearInbox,
  onInboxEvents,
  updateServiceNotifications,
  updateServiceResources,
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

  it('listServices and listRecipes return summaries on success and [] on failure', async () => {
    const sample = [
      {
        id: '1',
        recipeId: 'slack',
        name: 'Mail',
        state: 'active',
        active: true,
        iconSvg: '<svg/>',
        unreadLabel: '3',
        directCount: 3,
        indirectCount: 0,
        notificationsEnabled: true,
        audible: false,
        capturingMedia: false,
      },
    ];
    invokeMock.mockResolvedValueOnce(sample);
    expect(await listServices()).toEqual(sample);
    expect(invokeMock).toHaveBeenCalledWith('list_services');

    invokeMock.mockRejectedValueOnce(new Error('offline'));
    expect(await listServices()).toEqual([]);

    const recipes = [
      {
        id: 'slack',
        name: 'Slack',
        iconSvg: '<svg/>',
        serviceUrl: 'https://{teamId}.slack.com',
        hasTeamId: true,
        urlInputPrefix: 'https://',
        urlInputSuffix: '.slack.com',
        hasCustomUrl: false,
      },
    ];
    invokeMock.mockResolvedValueOnce(recipes);
    expect(await listRecipes()).toEqual(recipes);
    expect(invokeMock).toHaveBeenCalledWith('list_recipes');
  });

  it('workspace wrappers invoke the expected commands', async () => {
    invokeMock.mockRejectedValueOnce(new Error('not in tauri'));
    expect(await listWorkspaces()).toEqual([]);

    invokeMock.mockResolvedValueOnce('svc-1');
    expect(await switchWorkspace('ws-2')).toBe('svc-1');
    expect(invokeMock).toHaveBeenCalledWith('switch_workspace', { id: 'ws-2' });

    const look = { image: 'data:image/png;base64,AA==', color: '#112233' };
    invokeMock.mockResolvedValueOnce('ws-3');
    expect(await addWorkspace('Play', look)).toBe('ws-3');
    expect(invokeMock).toHaveBeenCalledWith('add_workspace', { name: 'Play', ...look });
    invokeMock.mockResolvedValueOnce(undefined);
    await updateWorkspace('ws-3', 'Play', look);
    expect(invokeMock).toHaveBeenCalledWith('update_workspace', {
      id: 'ws-3',
      name: 'Play',
      ...look,
    });

    invokeMock.mockResolvedValueOnce(undefined);
    await moveServiceToWorkspace('svc-1', 'ws-2');
    expect(invokeMock).toHaveBeenCalledWith('move_service_to_workspace', {
      serviceId: 'svc-1',
      workspaceId: 'ws-2',
      index: null,
    });
  });

  it('addService, addCustomService, activateService, and setModalOpen invoke expected commands', async () => {
    invokeMock.mockResolvedValueOnce('svc-slack');
    expect(
      await addService({
        recipeId: 'slack',
        name: 'Acme Slack',
        teamId: 'acme',
        notificationsEnabled: false,
      }),
    ).toBe('svc-slack');
    expect(invokeMock).toHaveBeenCalledWith('add_service', {
      recipeId: 'slack',
      name: 'Acme Slack',
      teamId: 'acme',
      customUrl: null,
      notificationsEnabled: false,
      workspaceId: null,
    });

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

  it('M3 DND, permission, and service settings wrappers invoke expected commands', async () => {
    invokeMock.mockResolvedValueOnce({ enabled: true, schedule: null });
    expect(await getDnd()).toEqual({ enabled: true, schedule: null });
    expect(invokeMock).toHaveBeenCalledWith('get_dnd');

    invokeMock.mockResolvedValueOnce({ enabled: false, schedule: null });
    expect(await setDnd(false)).toEqual({ enabled: false, schedule: null });
    expect(invokeMock).toHaveBeenCalledWith('set_dnd', { enabled: false });

    const prompts = [
      {
        requestId: 5,
        serviceId: 'svc-1',
        serviceName: 'Meet',
        kind: 'microphone',
        origin: 'https://meet.example',
      },
    ];
    invokeMock.mockResolvedValueOnce(prompts);
    expect(await listPermissionPrompts()).toEqual(prompts);
    expect(invokeMock).toHaveBeenCalledWith('list_permission_prompts');

    invokeMock.mockResolvedValueOnce(undefined);
    await respondPermissionPrompt(5, true, true);
    expect(invokeMock).toHaveBeenCalledWith('respond_permission_prompt', {
      requestId: 5,
      allow: true,
      remember: true,
    });

    const settings = {
      id: 'svc-1',
      name: 'Meet',
      notifications: { enabled: true, sound: false, showContent: true },
      permissions: { microphone: 'allow' },
    };
    invokeMock.mockResolvedValueOnce(settings);
    expect(await getServiceSettings('svc-1')).toEqual(settings);
    expect(invokeMock).toHaveBeenCalledWith('get_service_settings', { id: 'svc-1' });

    invokeMock.mockResolvedValueOnce({ id: 'svc-1' });
    await updateServiceNotifications('svc-1', settings.notifications);
    expect(invokeMock).toHaveBeenCalledWith('update_service_notifications', {
      id: 'svc-1',
      prefs: settings.notifications,
    });

    invokeMock.mockResolvedValueOnce({ id: 'svc-1' });
    await updateServiceBadge('svc-1', false);
    expect(invokeMock).toHaveBeenCalledWith('update_service_badge', { id: 'svc-1', show: false });

    invokeMock.mockResolvedValueOnce({ ...settings, permissions: {} });
    await resetServicePermissions('svc-1');
    expect(invokeMock).toHaveBeenCalledWith('reset_service_permissions', { id: 'svc-1' });

    const custom = { custom: { suspend_min: 2, hibernate_min: 30 } };
    invokeMock.mockResolvedValueOnce(custom);
    expect(await updateServiceResources('svc-1', custom)).toEqual(custom);
    expect(invokeMock).toHaveBeenCalledWith('update_service_resources', {
      id: 'svc-1',
      resources: custom,
    });

    invokeMock.mockResolvedValueOnce(undefined);
    await simulateToastClick(42);
    expect(invokeMock).toHaveBeenCalledWith('simulate_toast_click', { toastId: 42 });
  });

  it('inbox commands and events use the Rust names', async () => {
    invokeMock.mockResolvedValue(undefined);
    await openInboxEntry(7);
    expect(invokeMock).toHaveBeenLastCalledWith('open_inbox_entry', { entryId: 7 });
    await dismissInboxEntry(7);
    expect(invokeMock).toHaveBeenLastCalledWith('dismiss_inbox_entry', { entryId: 7 });
    await clearInbox();
    expect(invokeMock).toHaveBeenLastCalledWith('clear_inbox');
    invokeMock.mockRejectedValueOnce(new Error('no tauri'));
    expect(await listInbox()).toEqual([]);
    expect(invokeMock).toHaveBeenLastCalledWith('list_inbox');

    const off = [vi.fn(), vi.fn()];
    listenMock.mockResolvedValueOnce(off[0]).mockResolvedValueOnce(off[1]);
    const changed = vi.fn();
    const stop = await onInboxEvents(changed, vi.fn());
    const [name, handler] = listenMock.mock.calls.at(-2) as [string, (e: unknown) => void];
    expect(name).toBe('inbox-changed');
    handler({ payload: 3 });
    expect(changed).toHaveBeenCalledWith(3);
    stop();
    expect(off[0]).toHaveBeenCalledOnce();
    expect(off[1]).toHaveBeenCalledOnce();
  });

  it('onServiceEvents and onM3Events subscribe and detach cleanly', async () => {
    const u1 = vi.fn();
    const u2 = vi.fn();
    const u3 = vi.fn();
    const u4 = vi.fn();
    listenMock
      .mockResolvedValueOnce(u1)
      .mockResolvedValueOnce(u2)
      .mockResolvedValueOnce(u3)
      .mockResolvedValueOnce(u4);

    const onChange = vi.fn();
    const unlisten = await onServiceEvents(onChange);

    expect(listenMock).toHaveBeenNthCalledWith(1, 'service-added', onChange);
    expect(listenMock).toHaveBeenNthCalledWith(2, 'service-activated', onChange);
    expect(listenMock).toHaveBeenNthCalledWith(3, 'service-state-changed', onChange);
    expect(listenMock).toHaveBeenNthCalledWith(4, 'service-updated', onChange);

    unlisten();
    expect(u1).toHaveBeenCalledOnce();
    expect(u2).toHaveBeenCalledOnce();
    expect(u3).toHaveBeenCalledOnce();
    expect(u4).toHaveBeenCalledOnce();

    listenMock.mockReset();
    const pUn = vi.fn();
    const dUn = vi.fn();
    listenMock.mockResolvedValueOnce(pUn).mockResolvedValueOnce(dUn);
    const onPrompt = vi.fn();
    const onDnd = vi.fn();
    const unM3 = await onM3Events(onPrompt, onDnd);
    expect(listenMock).toHaveBeenNthCalledWith(1, 'permission-requested', expect.any(Function));
    expect(listenMock).toHaveBeenNthCalledWith(2, 'dnd-changed', expect.any(Function));
    unM3();
    expect(pUn).toHaveBeenCalledOnce();
    expect(dUn).toHaveBeenCalledOnce();
  });

  it('M4 recovery commands pass the right arguments', async () => {
    invokeMock.mockResolvedValue(undefined);
    await reloadService('svc-1');
    await waitUnresponsiveService('svc-1');
    await setTopInset(36);
    expect(invokeMock).toHaveBeenNthCalledWith(1, 'reload_service', { id: 'svc-1' });
    expect(invokeMock).toHaveBeenNthCalledWith(2, 'wait_unresponsive_service', { id: 'svc-1' });
    expect(invokeMock).toHaveBeenNthCalledWith(3, 'set_top_inset', { inset: 36 });
  });

  it('getDiagnostics and setTopInset tolerate running outside Tauri', async () => {
    invokeMock.mockRejectedValue(new Error('not in tauri'));
    expect(await getDiagnostics()).toEqual([]);
    await expect(setTopInset(0)).resolves.toBeUndefined();
  });

  it('onBrowserProcessExited listens for the browser-process-exited event', async () => {
    const un = vi.fn();
    listenMock.mockResolvedValueOnce(un);
    const cb = vi.fn();
    const unlisten = await onBrowserProcessExited(cb);
    expect(listenMock).toHaveBeenCalledWith('browser-process-exited', cb);
    unlisten();
    expect(un).toHaveBeenCalledOnce();
  });

  it('download folder picker and quit call their commands', async () => {
    invokeMock.mockResolvedValueOnce('M:\Downloads');
    expect(await chooseDownloadFolder()).toBe('M:\Downloads');
    expect(invokeMock).toHaveBeenCalledWith('choose_download_folder');
    invokeMock.mockResolvedValueOnce(null);
    expect(await chooseDownloadFolder()).toBeNull();

    invokeMock.mockResolvedValueOnce(undefined);
    await quitApp();
    expect(invokeMock).toHaveBeenCalledWith('quit_app');
  });
});
