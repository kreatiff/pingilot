<script lang="ts">
  import { onMount, onDestroy } from 'svelte';
  import {
    appInfo,
    listServices,
    listAllServices,
    listWorkspaces,
    switchWorkspace,
    addWorkspace,
    onWorkspacesChanged,
    type WorkspaceSummary,
    listRecipes,
    addService,
    activateService,
    setModalOpen,
    onServiceEvents,
    onM3Events,
    listInbox,
    openInboxEntry,
    dismissInboxEntry,
    clearInbox,
    onInboxEvents,
    type InboxEntry,
    getDnd,
    setDnd,
    listPermissionPrompts,
    respondPermissionPrompt,
    getServiceSettings,
    updateServiceBadge,
    updateServiceNotifications,
    updateServiceResources,
    resetServicePermissions,
    reloadService,
    waitUnresponsiveService,
    setTopInset,
    getDiagnostics,
    onBrowserProcessExited,
    onShortcut,
    showServiceMenu,
    reorderService,
    removeService,
    onServiceMenuEvents,
    updateServiceAppearance,
    getSettings,
    updateSettings,
    openRecipesFolder,
    getLicenses,
    getConfigLocation,
    exportConfig,
    beginImport,
    beginImportFromDisk,
    cancelImport,
    applyImport,
    chooseConfigLocation,
    inspectConfigTarget,
    type ConfigConflict,
    type ConfigTarget,
    chooseDownloadFolder,
    quitApp,
    setConfigLocation,
    onConfigChangedOnDisk,
    onConfigImported,
    onOnePasswordBar,
    onePasswordFill,
    onePasswordPick,
    onePasswordDismiss,
    opDetect,
    opTestConnection,
    type OpDetect,
    type FillBarState,
    type ConfigLocation,
    type ImportPreview,
    uiReady,
    rankServices,
    getHotkeyStatus,
    getPendingUpdate,
    checkForUpdate,
    installUpdate,
    onUpdateEvents,
    type UpdateInfo,
    type UpdateProgress,
    type AppSettings,
    type DiagnosticsRow,
    type AppInfo,
    type ServiceSummary,
    type RecipeSummary,
    type DndStatus,
    type PermissionPrompt,
    type ResourcePolicy,
    type ServiceSettings,
    type UnlistenFn,
  } from './lib/api';
  import { formatBytes, formatDiagnostics, formatIdle } from './lib/diagnostics';
  import Inbox from './lib/Inbox.svelte';
  import { inboxBadge } from './lib/inbox';
  import AddCatalog from './lib/AddCatalog.svelte';
  import Onboarding from './lib/Onboarding.svelte';
  import { markOnboardingDone, shouldShowOnboarding } from './lib/onboarding';
  import AppSettingsScreen from './lib/AppSettings.svelte';
  import ServiceSettingsScreen from './lib/ServiceSettings.svelte';
  import RailFolder from './lib/RailFolder.svelte';
  import RailServiceTile from './lib/RailServiceTile.svelte';
  import WorkspaceSettings from './lib/WorkspaceSettings.svelte';
  import {
    accountLabel,
    buildRail,
    focusOrder,
    nextFocus,
  } from './lib/rail';
  import { inkFor } from './lib/appearance';
  import { formatPermissionKind } from './lib/serviceSettings';

  let info = $state<AppInfo | null>(null);
  let services = $state<ServiceSummary[]>([]);
  let workspaces = $state<WorkspaceSummary[]>([]);
  let allServices = $state<ServiceSummary[]>([]);
  // The one workspace folder open in the rail (null: all collapsed). Follows the active workspace.
  let openWorkspaceId = $state<string | null>(null);
  let lastActiveWorkspaceId: string | null = null;
  // Roving focus inside the rail: the one tile that is a tab stop.
  let railFocusKey = $state<string | null>(null);
  // The workspace settings screen: a workspace id, 'new', or null when closed.
  let workspaceEditId = $state<string | null>(null);
  let newWorkspaceId = $state('');
  let newWorkspaceName = $state('');
  let recipes = $state<RecipeSummary[]>([]);
  let dnd = $state<DndStatus>({ enabled: false, schedule: null });
  let permissionPrompts = $state<PermissionPrompt[]>([]);
  let settingsService = $state<ServiceSettings | null>(null);
  // The two editor screens keep unsaved edits; these let App ask before replacing them.
  let serviceSettingsRef = $state<{ guarded: (action: () => void) => void } | undefined>();
  let appSettingsRef = $state<{ guarded: (action: () => void) => void } | undefined>();
  let workspaceEditRef = $state<
    { guarded: (action: () => void) => void; show: (id: string) => void } | undefined
  >();
  let rememberPermission = $state(false);
  let modalError = $state<string | null>(null);

  let showAddForm = $state(false);
  let showOnboarding = $state(false);
  let recipeSearch = $state('');
  let selectedRecipe = $state<RecipeSummary | 'custom' | null>(null);

  let diagnostics = $state<DiagnosticsRow[]>([]);
  let copied = $state(false);
  let browserExitedBanner = $state(false);

  // Height of the browser-exited banner. The service area is shifted down by
  // the same amount (set_top_inset) so the service HWND does not cover it.
  const BANNER_HEIGHT = 40;
  /** The Add Service workspace choice that creates a workspace first. */
  const NEW_WORKSPACE = '__new__';
  const FILL_BAR_HEIGHT = 40;


  let unlisten: UnlistenFn | null = null;
  let unlistenBrowser: UnlistenFn | null = null;
  let unlistenDisk: UnlistenFn | null = null;
  let unlistenImported: UnlistenFn | null = null;
  let unlistenBar: UnlistenFn | null = null;
  let unlistenM3: UnlistenFn | null = null;
  let unlistenInbox: UnlistenFn | null = null;
  let unlistenShortcut: UnlistenFn | null = null;
  let unlistenMenu: UnlistenFn | null = null;
  let unlistenUpdate: UnlistenFn | null = null;
  let unlistenWorkspaces: UnlistenFn | null = null;

  // ---- Updates (GitHub Releases) ------------------------------------------
  let update = $state<UpdateInfo | null>(null);
  let updateDismissed = $state(false);
  let updateBusy = $state(false);
  let updateProgress = $state<UpdateProgress | null>(null);
  let updateError = $state<string | null>(null);
  let updateCheckMessage = $state<string | null>(null);
  const updateVisible = $derived(update !== null && !updateDismissed);
  const updatePercent = $derived(
    updateProgress && updateProgress.total
      ? Math.min(100, Math.round((updateProgress.downloaded / updateProgress.total) * 100))
      : null,
  );

  async function onInstallUpdate() {
    updateBusy = true;
    updateError = null;
    updateProgress = null;
    try {
      await installUpdate();
    } catch (err) {
      updateError = typeof err === 'string' ? err : 'The update failed. Try again later.';
      updateBusy = false;
    }
  }

  async function onDismissUpdate() {
    updateDismissed = true;
    await syncBannerInset();
  }

  async function onCheckUpdate() {
    updateCheckMessage = 'Checking…';
    try {
      const found = await checkForUpdate();
      if (found) {
        update = found;
        updateDismissed = false;
        updateCheckMessage = `Version ${found.version} is available.`;
      } else {
        updateCheckMessage = 'Pingilot is up to date.';
      }
    } catch {
      updateCheckMessage = 'Could not check for updates.';
    }
    await syncBannerInset();
  }

  const SETTINGS_TABS = [
    { id: 'general', label: 'General' },
    { id: 'links', label: 'Links' },
    { id: 'notifications', label: 'Notifications' },
    { id: 'passwords', label: 'Passwords' },
    { id: 'performance', label: 'Performance' },
    { id: 'diagnostics', label: 'Diagnostics' },
    { id: 'recipes', label: 'Recipes' },
    { id: 'about', label: 'About' },
  ] as const;
  let showSettings = $state(false);
  let settings = $state<AppSettings | null>(null);
  let settingsTab = $state<(typeof SETTINGS_TABS)[number]['id']>('general');
  let settingsError = $state<string | null>(null);

  let removeTarget = $state<ServiceSummary | null>(null);
  let showQuitConfirm = $state(false);
  let servicesEl = $state<HTMLElement | null>(null);
  let dragId = $state<string | null>(null);
  let dropIndex = $state<number | null>(null);
  let dragDy = $state(0);
  let dragStart: { id: string; y: number; moved: boolean } | null = null;
  let suppressClick = false;
  let modalOpenSent = false;

  // Notification inbox. The entries are only fetched while the screen is open.
  let showInbox = $state(false);
  let inboxUnread = $state(0);
  let inboxEntries = $state<InboxEntry[]>([]);
  let inboxError = $state<string | null>(null);

  async function toggleInbox(open: boolean) {
    if (!open) {
      showInbox = false;
      inboxEntries = [];
      await syncModalState();
      return;
    }
    afterEditors(() => {
      void (async () => {
        closeOverlays('inbox');
        inboxError = null;
        [inboxEntries, allServices] = await Promise.all([listInbox(), listAllServices()]);
        showInbox = true;
        await syncModalState();
      })();
    });
  }

  async function onOpenInboxEntry(entry: InboxEntry) {
    try {
      // Rust shows the service; the service-activated event then closes this screen.
      await openInboxEntry(entry.id);
    } catch (err) {
      inboxError = String(err);
      inboxEntries = await listInbox();
    }
  }

  async function onDismissInboxEntry(entry: InboxEntry) {
    await dismissInboxEntry(entry.id);
    inboxEntries = await listInbox();
  }

  // Quick switcher (Ctrl+Shift+K)
  let showSwitcher = $state(false);
  let switcherQuery = $state('');
  let switcherIds = $state<string[]>([]);
  let switcherIndex = $state(0);
  const switcherRows = $derived(
    switcherIds
      .map((id) => allServices.find((s) => s.id === id))
      .filter((s): s is ServiceSummary => s !== undefined),
  );
  const workspaceNames = $derived(new Map(workspaces.map((w) => [w.id, w.name])));
  const chipWorkspace = $derived(workspaces.find((w) => w.isActive) ?? workspaces[0] ?? null);
  const railModel = $derived(
    buildRail({ workspaces, services: allServices, openWorkspaceId }),
  );
  const recipeNames = $derived(new Map(recipes.map((r) => [r.id, r.name])));
  const railOrder = $derived(focusOrder(railModel));
  /** The account part of a name ("Work" in "Gmail Work"); nothing when it just repeats the name. */
  function labelFor(service: ServiceSummary): string | undefined {
    const label = accountLabel(service.name, recipeNames.get(service.recipeId));
    return label && label.toLowerCase() !== service.name.trim().toLowerCase() ? label : undefined;
  }
  // Keep a valid tab stop: the active service, else the first tile.
  const railTabStop = $derived(
    railFocusKey && railOrder.includes(railFocusKey)
      ? railFocusKey
      : (railOrder.find((k) => k === `s:${activeService?.id}`) ?? railOrder[0] ?? null),
  );
  // When the active workspace changes (switch, toast click, shortcut), its folder opens.
  $effect(() => {
    const id = chipWorkspace?.id ?? null;
    if (id !== lastActiveWorkspaceId) {
      lastActiveWorkspaceId = id;
      openWorkspaceId = id;
    }
  });

  async function updateSwitcher() {
    const candidates = allServices
      .filter((s) => s.enabled)
      .map((s) => ({ id: s.id, name: s.name, unread: s.directCount + s.indirectCount }));
    try {
      switcherIds = await rankServices(switcherQuery, candidates);
    } catch {
      switcherIds = [];
    }
    switcherIndex = 0;
  }

  type Screen = 'inbox' | 'addForm' | 'settings' | 'switcher' | 'workspaceEdit' | 'serviceSettings';

  /** Close every screen except `keep`, so only one is ever open. */
  function closeOverlays(keep: Screen | null = null) {
    if (keep !== 'addForm') {
      showAddForm = false;
    }
    if (keep !== 'inbox') {
      showInbox = false;
      inboxEntries = [];
    }
    if (keep !== 'settings') showSettings = false;
    if (keep !== 'switcher') showSwitcher = false;
    if (keep !== 'serviceSettings') settingsService = null;
    if (keep !== 'workspaceEdit') workspaceEditId = null;
    removeTarget = null;
    modalError = null;
  }

  /** Run `action` now, or once the user agrees to drop unsaved edits in an editor screen. */
  function afterEditors(action: () => void) {
    if (settingsService && serviceSettingsRef) serviceSettingsRef.guarded(action);
    else if (workspaceEditId && workspaceEditRef) workspaceEditRef.guarded(action);
    else if (showSettings && appSettingsRef) appSettingsRef.guarded(action);
    else action();
  }

  async function toggleSwitcher(open: boolean) {
    if (!open) {
      showSwitcher = false;
      await syncModalState();
      return;
    }
    afterEditors(() => {
      void (async () => {
        closeOverlays('switcher');
        showSwitcher = true;
        switcherQuery = '';
        allServices = await listAllServices();
        await updateSwitcher();
        await syncModalState();
      })();
    });
  }

  // ---- Workspaces ------------------------------------------------------------
  async function openWorkspaceEditor(id: string | null) {
    if (id === null) {
      workspaceEditId = null;
      await syncModalState();
      return;
    }
    // Already open: switch its selection (it asks about unsaved edits) instead of remounting.
    if (workspaceEditId !== null && workspaceEditRef) {
      workspaceEditRef.show(id);
      return;
    }
    afterEditors(() => {
      void (async () => {
        closeOverlays('workspaceEdit');
        workspaceEditId = id;
        workspaces = await listWorkspaces();
        await syncModalState();
      })();
    });
  }

  async function onSwitchWorkspace(id: string) {
    try {
      // Switch first: Rust re-shows the service area itself, so closing the menu
      // afterwards does not flash the previous service.
      await switchWorkspace(id);
    } catch (err) {
      modalError = String(err);
    }
    workspaceEditId = null;
    if (showInbox) {
      // Rust may already have put a service on top of the inbox.
      showInbox = false;
      inboxEntries = [];
      modalOpenSent = false;
    }
    await refresh();
  }

  /** Click on a collapsed folder: activate that workspace and open its folder. */
  async function onExpandFolder(id: string) {
    openWorkspaceId = id;
    await onSwitchWorkspace(id);
  }

  /** Click on an open folder's header: collapse it. The active service does not change. */
  function onCollapseFolder() {
    openWorkspaceId = null;
  }

  async function pickSwitcher(id: string) {
    await toggleSwitcher(false);
    await activateService(id);
    await refresh();
  }

  function onSwitcherKeydown(event: KeyboardEvent) {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      const n = switcherRows.length;
      if (n === 0) return;
      switcherIndex = (switcherIndex + (event.key === 'ArrowDown' ? 1 : n - 1)) % n;
    } else if (event.key === 'Enter') {
      event.preventDefault();
      const row = switcherRows[switcherIndex];
      if (row) void pickSwitcher(row.id);
    }
  }

  const filteredRecipes = $derived(
    recipes.filter((r) => {
      const q = recipeSearch.trim().toLowerCase();
      return !q || r.name.toLowerCase().includes(q) || r.id.toLowerCase().includes(q);
    }),
  );

  const dragFrom = $derived(services.findIndex((s) => s.id === dragId));
  const activeService = $derived(services.find((s) => s.active) ?? services[0] ?? null);

  // 1Password fill bar, one state per service; only the visible service's is shown.
  let fillBars = $state<Record<string, FillBarState>>({});
  const activeBar = $derived(activeService ? (fillBars[activeService.id] ?? null) : null);
  const barVisible = $derived(
    activeBar !== null && activeBar.kind !== 'hidden' && activeBar.kind !== 'pick',
  );
  const pickerBar = $derived(activeBar !== null && activeBar.kind === 'pick' ? activeBar : null);
  const currentPrompt = $derived(permissionPrompts[0] ?? null);
  // A Crashed service has its HWND hidden by Rust, so the overlay is drawn
  // straight into this webview; "Not responding" is a modal (the page is live).
  const crashedActive = $derived(activeService?.state === 'crashed' ? activeService : null);
  const unresponsiveService = $derived(services.find((s) => s.unresponsive) ?? null);

  async function syncModalState() {
    const want =
      showOnboarding ||
      showAddForm ||
      settingsService !== null ||
      permissionPrompts.length > 0 ||
      unresponsiveService !== null ||
      removeTarget !== null ||
      showQuitConfirm ||
      importPreview !== null ||
      pickerBar !== null ||
      showSwitcher ||
      showInbox ||
      workspaceEditId !== null ||
      showSettings;
    if (want !== modalOpenSent) {
      modalOpenSent = want;
      await setModalOpen(want);
    }
  }

  async function refresh() {
    [services, workspaces, allServices] = await Promise.all([
      listServices(),
      listWorkspaces(),
      listAllServices(),
    ]);
    if (showSettings && settingsTab === 'diagnostics') diagnostics = await getDiagnostics();
    await syncModalState();
  }

  /** Fade out the splash from index.html, then remove it. */
  function hideSplash() {
    const splash = document.getElementById('splash');
    if (!splash) return;
    splash.classList.add('done');
    setTimeout(() => splash.remove(), 400);
  }

  onMount(async () => {
    // Never leave the splash up if startup fails part way.
    setTimeout(hideSplash, 5000);
    const [loadedInfo, loadedRecipes, loadedDnd, loadedPrompts] = await Promise.all([
      appInfo(),
      listRecipes(),
      getDnd(),
      listPermissionPrompts(),
    ]);
    info = loadedInfo;
    recipes = loadedRecipes;
    dnd = loadedDnd;
    permissionPrompts = loadedPrompts;
    await refresh();
    showOnboarding = shouldShowOnboarding(allServices.length);
    await syncModalState();
    hideSplash();
    // Tell Rust the UI is up (it then shows the window). Not tied to a frame: a window that is
    // still hidden may not run animation frames.
    uiReady();

    unlisten = await onServiceEvents(refresh);
    unlistenWorkspaces = await onWorkspacesChanged(refresh);
    unlistenInbox = await onInboxEvents(
      async (unread) => {
        inboxUnread = unread;
        if (showInbox) inboxEntries = await listInbox();
      },
      () => {
        if (!showInbox) return;
        // Rust already put the service on top of this screen (entry, toast or rail click).
        showInbox = false;
        inboxEntries = [];
        modalOpenSent = false;
        void syncModalState();
      },
    );
    inboxUnread = (await listInbox()).filter((e) => !e.read).length;
    unlistenShortcut = await onShortcut(async (kind) => {
      if (kind === 'quick-switcher') {
        await toggleSwitcher(!showSwitcher);
      } else if (kind === 'settings') {
        await toggleSettings(true);
      } else if (kind === 'confirm-quit') {
        await openQuitConfirm();
      } else if (kind === 'activated') {
        // Rust already switched service and showed it; drop any open dialog.
        closeOverlays();
        modalOpenSent = false;
        await refresh();
      }
    });
    unlistenMenu = await onServiceMenuEvents(
      (id) => void openServiceSettings(id),
      async (id) => {
        const target = services.find((s) => s.id === id) ?? null;
        if (!target) return;
        afterEditors(() => {
          closeOverlays();
          removeTarget = target;
          void syncModalState();
        });
      },
    );
    unlistenDisk = await onConfigChangedOnDisk(async () => {
      if (importPreview) return;
      diskChangeBanner = true;
      await syncBannerInset();
    });
    unlistenImported = await onConfigImported(refresh);
    unlistenBar = await onOnePasswordBar(async (event) => {
      const { serviceId, ...state } = event;
      await setFillBar(serviceId, state as FillBarState);
    });
    unlistenBrowser = await onBrowserProcessExited(async () => {
      browserExitedBanner = true;
      await syncBannerInset();
    });
    unlistenUpdate = await onUpdateEvents({
      available: async (info) => {
        if (update?.version !== info.version) updateDismissed = false;
        update = info;
        await syncBannerInset();
      },
      progress: (p) => {
        updateProgress = p;
      },
      installing: () => {
        updateProgress = null;
      },
    });
    update = await getPendingUpdate();
    if (update) await syncBannerInset();
    unlistenM3 = await onM3Events(
      async (prompt) => {
        if (!permissionPrompts.some((p) => p.requestId === prompt.requestId)) {
          permissionPrompts = [...permissionPrompts, prompt];
          rememberPermission = false;
          modalError = null;
          await syncModalState();
        }
      },
      (nextDnd) => {
        dnd = nextDnd;
      },
    );
  });

  onDestroy(() => {
    unlisten?.();
    unlistenM3?.();
    unlistenInbox?.();
    unlistenShortcut?.();
    unlistenMenu?.();
    unlistenBrowser?.();
    unlistenDisk?.();
    unlistenImported?.();
    unlistenBar?.();
    unlistenUpdate?.();
    unlistenWorkspaces?.();
  });

  // Escape closes the dialogs that are safe to dismiss. A permission request
  // is never dismissed by accident: it needs an explicit Allow or Deny.
  function onWindowKeydown(event: KeyboardEvent) {
    if (event.key !== 'Escape' || event.defaultPrevented || currentPrompt) return;
    if (showQuitConfirm) void cancelQuit();
    else if (importPreview) void closeImport();
    else if (removeTarget) void cancelRemove();
    else if (workspaceEditId) {
      const close = () => void openWorkspaceEditor(null);
      if (workspaceEditRef) workspaceEditRef.guarded(close);
      else close();
    } else if (settingsService) {
      const close = () => void closeServiceSettings();
      if (serviceSettingsRef) serviceSettingsRef.guarded(close);
      else close();
    } else if (showSwitcher) void toggleSwitcher(false);
    else if (showInbox) void toggleInbox(false);
    else if (showSettings) {
      const close = () => void toggleSettings(false);
      if (appSettingsRef) appSettingsRef.guarded(close);
      else close();
    }
    else if (showAddForm) {
      if (selectedRecipe !== null) selectedRecipe = null;
      else void toggleAddForm(false);
    }
  }

  async function toggleSettings(open: boolean) {
    settingsError = null;
    if (!open) {
      showSettings = false;
      await syncModalState();
      return;
    }
    afterEditors(() => void openSettingsScreen());
  }

  async function openSettingsScreen() {
    closeOverlays('settings');
    settingsTab = 'general';
    showSettings = true;
    try {
      settings = await getSettings();
      await loadConfigLocation();
    } catch (err) {
      settingsError = String(err);
    }
    await syncModalState();
  }

  let licensesText = $state<string | null>(null);
  async function toggleLicenses() {
    if (licensesText !== null) {
      licensesText = null;
      return;
    }
    try {
      licensesText = await getLicenses();
    } catch (err) {
      settingsError = String(err);
    }
  }

  async function onOpenRecipes() {
    try {
      await openRecipesFolder();
    } catch (err) {
      settingsError = String(err);
    }
  }

  // ---- Quit confirmation (Ctrl+Q with "Ask before quitting" on) -------------
  async function openQuitConfirm() {
    afterEditors(() => {
      closeOverlays();
      showQuitConfirm = true;
      void syncModalState();
    });
  }

  async function cancelQuit() {
    showQuitConfirm = false;
    await syncModalState();
  }

  async function confirmQuit() {
    try {
      await quitApp();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function cancelRemove() {
    removeTarget = null;
    modalError = null;
    await syncModalState();
  }

  async function confirmRemove() {
    const target = removeTarget;
    if (!target) return;
    modalError = null;
    try {
      await removeService(target.id);
      removeTarget = null;
      modalOpenSent = false;
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  // Pointer-based drag to reorder (HTML5 drag and drop is unreliable inside
  // WebView2 when the host handles file drops). A press that moves less than a
  // few pixels stays an ordinary click.
  function onServicePointerDown(event: PointerEvent, id: string) {
    if (event.button !== 0) return;
    dragStart = { id, y: event.clientY, moved: false };
    (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
  }

  function onServicePointerMove(event: PointerEvent) {
    if (!dragStart || !servicesEl) return;
    if (!dragStart.moved && Math.abs(event.clientY - dragStart.y) < 6) return;
    dragStart.moved = true;
    dragId = dragStart.id;
    dragDy = event.clientY - dragStart.y;
    const items = Array.from(servicesEl.querySelectorAll<HTMLElement>('.service'));
    let best = 0;
    let bestDistance = Number.POSITIVE_INFINITY;
    items.forEach((el, i) => {
      const r = el.getBoundingClientRect();
      // The dragged icon is translated to follow the pointer; measure its slot.
      const shift = el.classList.contains('dragging') ? dragDy : 0;
      const distance = Math.abs(event.clientY - (r.top - shift + r.height / 2));
      if (distance < bestDistance) {
        bestDistance = distance;
        best = i;
      }
    });
    dropIndex = best;
  }

  async function onServicePointerUp() {
    const start = dragStart;
    dragStart = null;
    if (!start?.moved) return;
    // The click that follows a drag must not activate. Some drags end without a
    // click at all, so the flag also expires on its own instead of eating the
    // next real click.
    suppressClick = true;
    setTimeout(() => (suppressClick = false), 0);
    const target = dropIndex;
    dragId = null;
    dropIndex = null;
    dragDy = 0;
    const from = services.findIndex((s) => s.id === start.id);
    if (target !== null && target !== from) {
      try {
        await reorderService(start.id, target);
      } catch (err) {
        console.error(err);
      }
      await refresh();
    }
  }

  function onServiceClick(service: ServiceSummary) {
    if (suppressClick) {
      suppressClick = false;
      return;
    }
    if (!service.enabled) {
      // A disabled service has nothing to show: offer its menu, which has Enable.
      void showServiceMenu(service.id);
      return;
    }
    void onActivate(service.id);
  }

  function onServiceContextMenu(event: MouseEvent, id: string) {
    event.preventDefault();
    void showServiceMenu(id);
  }

  function focusOnMount(node: HTMLElement) {
    node.focus();
  }

  function svgDataUrl(svg: string): string {
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  }

  // ---- Rail keyboard: one tab stop, Up/Down/Home/End roving ---------------------------
  function onRailKeydown(event: KeyboardEvent) {
    const target = (event.target as HTMLElement).closest<HTMLElement>('[data-rail-key]');
    if (!target || event.altKey || event.ctrlKey || event.metaKey) return;
    const next = nextFocus(railOrder, target.dataset.railKey ?? null, event.key);
    if (next === null) return;
    event.preventDefault();
    railFocusKey = next;
    servicesEl?.querySelector<HTMLElement>(`[data-rail-key="${next}"]`)?.focus();
  }

  function onRailFocusIn(event: FocusEvent) {
    const key = (event.target as HTMLElement).closest<HTMLElement>('[data-rail-key]')?.dataset
      .railKey;
    if (key) railFocusKey = key;
  }

  // Fade the scrolling middle region's edges only when there is more to see.
  let fadeTop = $state(false);
  let fadeBottom = $state(false);
  function updateFades() {
    if (!servicesEl) return;
    fadeTop = servicesEl.scrollTop > 2;
    fadeBottom = servicesEl.scrollTop + servicesEl.clientHeight < servicesEl.scrollHeight - 2;
  }
  $effect(() => {
    void railModel;
    void services;
    if (!servicesEl) return;
    queueMicrotask(updateFades);
    const observer = new ResizeObserver(updateFades);
    observer.observe(servicesEl);
    return () => observer.disconnect();
  });

  /** Finish (or skip) the first-run walkthrough and go straight to Add Service. */
  async function finishOnboarding() {
    markOnboardingDone();
    showOnboarding = false;
    await openAddForm();
  }

  /** Settings → About → Show welcome tour. Ends at Add Service, like the first run. */
  function replayOnboarding() {
    afterEditors(() => {
      closeOverlays();
      showOnboarding = true;
      void syncModalState();
    });
  }

  async function toggleAddForm(open: boolean, workspaceId?: string) {
    if (!open) {
      showAddForm = false;
      await syncModalState();
      return;
    }
    afterEditors(() => void openAddForm(workspaceId));
  }

  async function openAddForm(workspaceId?: string) {
    closeOverlays('addForm');
    showAddForm = true;
    newWorkspaceId =
      workspaceId ?? workspaces.find((w) => w.isActive)?.id ?? workspaces[0]?.id ?? '';
    newWorkspaceName = '';
    recipeSearch = '';
    selectedRecipe = null;
    if (recipes.length === 0) {
      recipes = await listRecipes();
    }
    await syncModalState();
  }

  function pickRecipe(choice: RecipeSummary | 'custom') {
    selectedRecipe = choice;
  }

  async function onActivate(id: string) {
    afterEditors(() => {
      void (async () => {
        closeOverlays();
        modalOpenSent = permissionPrompts.length > 0 || unresponsiveService !== null;
        await activateService(id);
        await refresh();
        await syncModalState();
      })();
    });
  }

  async function syncBannerInset() {
    await setTopInset(bannerOffset() + (barVisible ? FILL_BAR_HEIGHT : 0));
  }

  /** Height taken by the stacked banners: the update ribbon, then the engine/config one. */
  function bannerOffset(): number {
    return (
      (updateVisible ? BANNER_HEIGHT : 0) +
      (browserExitedBanner || diskChangeBanner ? BANNER_HEIGHT : 0)
    );
  }

  // The strip shrinks the service area like a banner does, so the page is not covered.
  $effect(() => {
    void barVisible;
    void updateVisible;
    void syncBannerInset();
  });

  async function setFillBar(id: string, state: FillBarState) {
    fillBars = { ...fillBars, [id]: state };
    await syncModalState();
  }

  async function onFillBarFill() {
    if (!activeService) return;
    await onePasswordFill(activeService.id);
  }

  async function onFillBarDismiss() {
    if (!activeService) return;
    await setFillBar(activeService.id, { kind: 'hidden' });
    await onePasswordDismiss(activeService.id);
  }

  async function onPickLogin(itemId: string) {
    if (!activeService) return;
    const id = activeService.id;
    await setFillBar(id, { kind: 'waiting' });
    await onePasswordPick(id, itemId);
  }

  async function dismissBrowserBanner() {
    browserExitedBanner = false;
    await syncBannerInset();
  }

  // ---- Config export / import / location ---------------------------------
  let configLocation = $state<ConfigLocation | null>(null);
  let exportMachine = $state(false);
  let configNote = $state<string | null>(null);
  let diskChangeBanner = $state(false);
  let importPreview = $state<ImportPreview | null>(null);
  let importServiceIds = $state<string[]>([]);
  let importGeneral = $state(true);
  let importMachine = $state(false);
  let importError = $state<string | null>(null);
  let importFromDisk = $state(false);

  const importNothingSelected = $derived(
    importPreview !== null &&
      importServiceIds.length === 0 &&
      !(importGeneral && importPreview.general.length > 0) &&
      !(importMachine && importPreview.machine.length > 0),
  );

  async function loadConfigLocation() {
    try {
      configLocation = await getConfigLocation();
    } catch (err) {
      configNote = String(err);
    }
  }

  async function onExportConfig() {
    configNote = null;
    try {
      const path = await exportConfig(exportMachine);
      if (path) configNote = `Exported to ${path}`;
    } catch (err) {
      configNote = String(err);
    }
  }

  function startReview(preview: ImportPreview, fromDisk: boolean) {
    importPreview = preview;
    importServiceIds = preview.services.map((s) => s.id);
    importGeneral = true;
    importMachine = false;
    importError = null;
    importFromDisk = fromDisk;
    closeOverlays();
  }

  async function onImportConfig() {
    configNote = null;
    try {
      const preview = await beginImport();
      if (!preview) return;
      startReview(preview, false);
      await syncModalState();
    } catch (err) {
      configNote = String(err);
    }
  }

  async function onReviewDiskChange() {
    diskChangeBanner = false;
    await syncBannerInset();
    try {
      startReview(await beginImportFromDisk(), true);
      await syncModalState();
    } catch (err) {
      importError = String(err);
    }
  }

  async function onIgnoreDiskChange() {
    diskChangeBanner = false;
    await syncBannerInset();
  }

  async function closeImport() {
    importPreview = null;
    importError = null;
    await cancelImport();
    await syncModalState();
  }

  function toggleImportService(id: string, on: boolean) {
    importServiceIds = on
      ? [...importServiceIds, id]
      : importServiceIds.filter((existing) => existing !== id);
  }

  async function confirmImport() {
    if (!importPreview) return;
    importError = null;
    try {
      const result = await applyImport({
        serviceIds: importServiceIds,
        generalSettings: importGeneral,
        machineSettings: importMachine,
      });
      importPreview = null;
      configNote = `Imported: ${result.added} added, ${result.updated} updated${
        result.settingsApplied ? ', settings applied' : ''
      }.`;
      await refresh();
      await syncModalState();
      if (!importFromDisk) await toggleSettings(true);
    } catch (err) {
      importError = String(err);
    }
  }

  /** A new location that already holds a file: waits here until the user says what to do. */
  let moveConflict = $state<{ path: string | null; target: ConfigTarget } | null>(null);

  async function moveConfigTo(path: string | null) {
    configNote = null;
    moveConflict = null;
    try {
      const target = await inspectConfigTarget(path);
      if (target.exists) {
        moveConflict = { path, target };
        return;
      }
      configLocation = await setConfigLocation(path);
      configNote = path
        ? `The config now lives in ${configLocation.path}. The old file was left where it was.`
        : 'The config is back in the default location.';
    } catch (err) {
      configNote = String(err);
    }
  }

  async function onMoveConfig() {
    try {
      const path = await chooseConfigLocation();
      if (path) await moveConfigTo(path);
    } catch (err) {
      configNote = String(err);
    }
  }

  async function onResetConfigLocation() {
    await moveConfigTo(null);
  }

  async function resolveMoveConflict(choice: ConfigConflict) {
    if (!moveConflict) return;
    const { path } = moveConflict;
    try {
      // `use_existing` restarts the app, so this only returns for `replace_with_current`.
      configLocation = await setConfigLocation(path, choice);
      moveConflict = null;
      configNote = `The config now lives in ${configLocation.path}. The file that was there was kept as config.old-<time>.json next to it.`;
    } catch (err) {
      moveConflict = null;
      configNote = String(err);
    }
  }

  async function onReload(id: string) {
    modalError = null;
    try {
      await reloadService(id);
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function onWait(id: string) {
    modalError = null;
    try {
      await waitUnresponsiveService(id);
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function selectSettingsTab(id: (typeof SETTINGS_TABS)[number]['id']) {
    settingsTab = id;
    if (id === 'diagnostics') {
      copied = false;
      modalError = null;
      diagnostics = await getDiagnostics();
    }
  }

  async function copyDiagnostics() {
    try {
      await navigator.clipboard.writeText(formatDiagnostics(diagnostics, info?.version ?? null));
      copied = true;
    } catch (err) {
      modalError = String(err);
    }
  }

  async function onToggleDnd() {
    dnd = await setDnd(!dnd.enabled);
  }

  const settingsSummary = $derived(
    settingsService ? allServices.find((svc) => svc.id === settingsService?.id) : undefined,
  );
  const settingsWorkspaceName = $derived(
    workspaces.find((w) => w.id === settingsSummary?.workspaceId)?.name ?? '',
  );
  const settingsIconSvg = $derived(settingsSummary?.iconSvg ?? null);

  async function openServiceSettings(id: string) {
    if (settingsService?.id === id) return;
    let next: ServiceSettings;
    try {
      next = await getServiceSettings(id);
    } catch (err) {
      modalError = String(err);
      return;
    }
    afterEditors(() => {
      closeOverlays('serviceSettings');
      settingsService = next;
      void syncModalState();
    });
  }

  async function closeServiceSettings() {
    settingsService = null;
    modalError = null;
    await syncModalState();
  }

  async function answerPermissionPrompt(allow: boolean) {
    const prompt = currentPrompt;
    if (!prompt) return;
    modalError = null;
    try {
      await respondPermissionPrompt(prompt.requestId, allow, rememberPermission);
      permissionPrompts = permissionPrompts.filter((p) => p.requestId !== prompt.requestId);
      rememberPermission = false;
      await syncModalState();
    } catch (err) {
      modalError = String(err);
    }
  }

  /** Settings a new service starts with; the add screen edits a copy of these. */
  function newServiceDefaults(name: string): ServiceSettings {
    return {
      id: '',
      name,
      notifications: { enabled: true, sound: true, showContent: true },
      permissions: {},
      appearance: { text: null, image: null, background: null },
      resources: 'default',
      showBadge: true,
    };
  }

  /** Create the service (and its workspace first, when asked); the add screen applies the rest. */
  async function createService(input: {
    name: string;
    teamId: string | null;
    customUrl: string | null;
    workspaceId: string;
    newWorkspaceName: string;
    notificationsEnabled: boolean;
  }): Promise<string> {
    if (!selectedRecipe) throw new Error('No service picked');
    let workspaceId: string | null = input.workspaceId || null;
    if (input.workspaceId === NEW_WORKSPACE) {
      workspaceId = await addWorkspace(input.newWorkspaceName, { image: null, color: null });
    }
    return addService({
      workspaceId,
      recipeId: selectedRecipe === 'custom' ? 'custom' : selectedRecipe.id,
      name: input.name,
      teamId: input.teamId,
      customUrl: input.customUrl,
      notificationsEnabled: input.notificationsEnabled,
    });
  }

  async function finishAdd(id: string) {
    selectedRecipe = null;
    showAddForm = false;
    modalOpenSent = permissionPrompts.length > 0;
    await setModalOpen(false);
    await activateService(id);
    await refresh();
    await syncModalState();
  }
</script>

<!--
  SPEC "UI shell": this webview fills the window and sits UNDER the service
  webviews, which cover everything right of the rail. Modals hide the active
  service webview so they can use the full window.
-->
<svelte:window onkeydown={onWindowKeydown} />

{#if workspaceEditId}
  <WorkspaceSettings
    bind:this={workspaceEditRef}
    {workspaces}
    initialId={workspaceEditId}
    onclose={() => openWorkspaceEditor(null)}
    onchanged={refresh}
  />
{/if}

{#if showInbox}
  <Inbox
    entries={inboxEntries}
    services={allServices}
    error={inboxError}
    onopen={onOpenInboxEntry}
    ondismiss={onDismissInboxEntry}
    onclear={() => clearInbox()}
    onclose={() => toggleInbox(false)}
  />
{/if}

<div class="shell">
  <nav class="rail" aria-label="Rail">
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="rail-scroll"
      role="group"
      aria-label="Workspaces and services"
      class:fade-top={fadeTop}
      class:fade-bottom={fadeBottom}
      bind:this={servicesEl}
      onscroll={updateFades}
      onkeydown={onRailKeydown}
      onfocusin={onRailFocusIn}
    >
      {#each railModel.folders as folder (folder.workspace.id)}
        {#if railModel.flat}
          <div class="flat">
            {#each folder.services as service, i (service.id)}
              {@render serviceTile(service, i)}
            {/each}
            <button
              type="button"
              class="flat-add"
              data-rail-key={`a:${folder.workspace.id}`}
              data-testid="folder-add"
              tabindex={railTabStop === `a:${folder.workspace.id}` ? 0 : -1}
              title="Add service"
              aria-label="Add service"
              onclick={() => toggleAddForm(true, folder.workspace.id)}
            >
              <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
            </button>
          </div>
        {:else}
          <RailFolder
            {folder}
            focusKey={railTabStop}
            tile={serviceTile}
            ontoggle={onCollapseFolder}
            onexpand={() => onExpandFolder(folder.workspace.id)}
            onadd={() => toggleAddForm(true, folder.workspace.id)}
            onsettings={() => openWorkspaceEditor(folder.workspace.id)}
          />
        {/if}
      {/each}
    </div>
    <div class="rail-divider" aria-hidden="true"></div>
    <div class="rail-footer">
      <button
        class="rail-btn"
        type="button"
        data-testid="inbox-btn"
        title="Inbox"
        aria-label={inboxUnread > 0 ? `Inbox, ${inboxUnread} unread` : 'Inbox'}
        aria-pressed={showInbox}
        onclick={() => toggleInbox(!showInbox)}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <rect x="4" y="4" width="16" height="16" rx="2" />
          <path d="M4 13h3l3 3h4l3-3h3" />
        </svg>
        {#if inboxUnread > 0}
          <span class="rail-badge" aria-hidden="true">{inboxBadge(inboxUnread)}</span>
        {/if}
      </button>
      <button
        class="rail-btn"
        class:dnd-active={dnd.enabled}
        type="button"
        data-testid="dnd-toggle"
        title={dnd.enabled ? 'Do Not Disturb: On' : 'Do Not Disturb: Off'}
        aria-label="Do Not Disturb"
        aria-pressed={dnd.enabled}
        onclick={onToggleDnd}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path d="M6 9a6 6 0 0 1 12 0c0 6 2 7.5 2 7.5H4S6 15 6 9z" />
          <path d="M10 20a2 2 0 0 0 4 0" />
          {#if dnd.enabled}<path d="M4 4l16 16" />{/if}
        </svg>
      </button>
      <button
        class="rail-btn"
        type="button"
        data-testid="manage-workspaces-btn"
        title="Manage workspaces"
        aria-label="Manage workspaces"
        onclick={() => openWorkspaceEditor(chipWorkspace?.id ?? 'new')}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path d="M12 3l9 5-9 5-9-5 9-5z" />
          <path d="M3 13l9 5 9-5" />
        </svg>
      </button>
      <button
        class="rail-btn"
        type="button"
        data-testid="app-settings-btn"
        title="Settings"
        aria-label="Settings"
        onclick={() => toggleSettings(!showSettings)}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path
            d="M19.4 13a7.6 7.6 0 0 0 0-2l2-1.6a.5.5 0 0 0 .1-.6l-1.9-3.3a.5.5 0 0 0-.6-.2l-2.4 1a7.4 7.4 0 0 0-1.7-1l-.4-2.5a.5.5 0 0 0-.5-.4h-3.8a.5.5 0 0 0-.5.4l-.4 2.5a7.4 7.4 0 0 0-1.7 1l-2.4-1a.5.5 0 0 0-.6.2L2.5 8.8a.5.5 0 0 0 .1.6l2 1.6a7.6 7.6 0 0 0 0 2l-2 1.6a.5.5 0 0 0-.1.6l1.9 3.3c.1.2.4.3.6.2l2.4-1c.5.4 1.1.7 1.7 1l.4 2.5c0 .2.3.4.5.4h3.8c.2 0 .5-.2.5-.4l.4-2.5c.6-.3 1.2-.6 1.7-1l2.4 1c.2.1.5 0 .6-.2l1.9-3.3a.5.5 0 0 0-.1-.6z"
          />
          <circle cx="12" cy="12" r="3" />
        </svg>
      </button>
    </div>
  </nav>

  {#snippet serviceTile(service: ServiceSummary, i: number)}
    <RailServiceTile
      {service}
      index={i}
      label={labelFor(service)}
      focusKey={railTabStop}
      dragging={dragId === service.id}
      dropBefore={dragId !== null && dragId !== service.id && dropIndex === i && i < dragFrom}
      dropAfter={dragId !== null && dragId !== service.id && dropIndex === i && i > dragFrom}
      {dragDy}
      onclick={() => onServiceClick(service)}
      oncontextmenu={(e) => onServiceContextMenu(e, service.id)}
      onpointerdown={(e) => onServicePointerDown(e, service.id)}
      onpointermove={onServicePointerMove}
      onpointerup={onServicePointerUp}
    />
  {/snippet}

  {#if updateVisible && update}
    <div
      class="banner update-banner"
      role="status"
      data-testid="update-banner"
      style:height="{BANNER_HEIGHT}px"
    >
      <span>
        {#if updateBusy}
          {updateError ??
            (updatePercent !== null
              ? `Downloading Pingilot ${update.version}… ${updatePercent}%`
              : `Updating to Pingilot ${update.version}…`)}
        {:else}
          {updateError ?? `Pingilot ${update.version} is available.`}
        {/if}
      </span>
      <span class="banner-actions">
        <button
          type="button"
          class="primary"
          data-testid="update-install"
          disabled={updateBusy && !updateError}
          onclick={onInstallUpdate}
        >
          {updateError ? 'Retry' : 'Update and restart'}
        </button>
        {#if !updateBusy || updateError}
          <button type="button" data-testid="update-dismiss" onclick={onDismissUpdate}>Later</button>
        {/if}
      </span>
    </div>
  {/if}

  {#if browserExitedBanner}
    <div
      class="banner"
      role="status"
      data-testid="browser-exited-banner"
      style:top="{updateVisible ? BANNER_HEIGHT : 0}px"
      style:height="{BANNER_HEIGHT}px"
    >
      <span>The browser engine restarted. Your services are reloading.</span>
      <button type="button" onclick={dismissBrowserBanner}>Dismiss</button>
    </div>
  {/if}

  {#if barVisible && activeBar}
    <div
      class="fillbar"
      role="status"
      data-testid="fill-bar"
      style:top="{bannerOffset()}px"
      style:height="{FILL_BAR_HEIGHT}px"
    >
      {#if activeBar.kind === 'available'}
        <span class="fillbar-lead">
          <span class="fillbar-icon" aria-hidden="true">
            <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="8" cy="15" r="4" /><path d="M10.8 12.2 20 3m-4 4 3 3m-5-1 2 2" /></svg>
          </span>
          <span class="fillbar-text">
            <strong>{activeBar.host}</strong>
            <span class="fillbar-count">
              {activeBar.count === null
                ? 'saved login'
                : `${activeBar.count} saved login${activeBar.count === 1 ? '' : 's'}`}
            </span>
          </span>
        </span>
        <span class="banner-actions">
          <button type="button" class="primary" data-testid="fill-bar-fill" onclick={onFillBarFill}>
            Fill <kbd>Ctrl+\</kbd>
          </button>
          <button type="button" class="fillbar-close" aria-label="Hide" onclick={onFillBarDismiss}>
            &times;
          </button>
        </span>
      {:else if activeBar.kind === 'waiting'}
        <span class="fillbar-lead" data-testid="fill-bar-waiting">
          <span class="fillbar-spinner" aria-hidden="true"></span>
          <span>Waiting for 1Password&hellip;</span>
        </span>
      {:else if activeBar.kind === 'error'}
        <span class="fillbar-lead" data-testid="fill-bar-error">
          <span class="fillbar-icon error" aria-hidden="true">!</span>
          <span>{activeBar.message}</span>
        </span>
        <button type="button" class="fillbar-close" aria-label="Hide" onclick={onFillBarDismiss}>
          &times;
        </button>
      {/if}
    </div>
  {/if}

  {#if diskChangeBanner && !browserExitedBanner}
    <div
      class="banner"
      role="status"
      data-testid="disk-change-banner"
      style:top="{updateVisible ? BANNER_HEIGHT : 0}px"
      style:height="{BANNER_HEIGHT}px"
    >
      <span>The config file was changed outside Pingilot.</span>
      <span class="banner-actions">
        <button type="button" onclick={onReviewDiskChange}>Review changes</button>
        <button type="button" onclick={onIgnoreDiskChange}>Ignore</button>
      </span>
    </div>
  {/if}

  {#if importPreview}
    <div class="settings-screen" role="region" aria-label="Import" data-testid="import-dialog">
      <nav class="settings-nav" aria-label="Import">
        <div class="settings-nav-header">
          <span>{importFromDisk ? 'Config changed' : 'Import config'}</span>
        </div>
        <div class="settings-nav-actions">
          <button
            type="button"
            class="primary"
            data-testid="import-confirm"
            disabled={importNothingSelected}
            onclick={confirmImport}
          >
            Import
          </button>
          <button type="button" onclick={closeImport}>Cancel</button>
        </div>
      </nav>
      <div class="settings-pane">
      <h2 class="pane-title">
        {importFromDisk ? 'Config changed outside Pingilot' : 'Import config'}
      </h2>
      <p class="meta">
        Choose what to bring in. Services are added or updated, never deleted. Sign-ins are not in
        the file, so new services start signed out. Permissions you granted and shared sign-in
        profiles are never imported.
      </p>

      <div class="settings-section">
        <h3>Services</h3>
        {#if importPreview.services.length === 0}
          <p class="meta">
            No service changes{importPreview.unchangedServices > 0
              ? ` (${importPreview.unchangedServices} already the same)`
              : ''}.
          </p>
        {:else}
          <ul class="import-list">
            {#each importPreview.services as change (change.id)}
              <li>
                <label class="checkbox-row">
                  <input
                    type="checkbox"
                    data-testid="import-service"
                    checked={importServiceIds.includes(change.id)}
                    onchange={(e) => toggleImportService(change.id, e.currentTarget.checked)}
                  />
                  <span>
                    <strong>{change.name}</strong>
                    <span class="tag" class:tag-new={change.kind === 'new'}>
                      {change.kind === 'new' ? 'New' : 'Changed'}
                    </span>
                    <span class="meta import-url" data-testid="import-url">{change.url}</span>
                    {#if change.fields.length > 0}
                      <span class="meta">Changes: {change.fields.join(', ')}</span>
                    {/if}
                    {#if change.resetsTrust}
                      <span class="warn">Moves to a different site: its granted permissions and shared sign-in profile are reset.</span>
                    {/if}
                    {#if change.customCode}
                      <span class="warn">Includes custom code that will run in this service.</span>
                    {/if}
                  </span>
                </label>
              </li>
            {/each}
          </ul>
        {/if}
      </div>

      <div class="settings-section">
        <label class="checkbox-row">
          <input
            type="checkbox"
            data-testid="import-general"
            bind:checked={importGeneral}
            disabled={importPreview.general.length === 0}
          />
          <span><strong>General settings</strong></span>
        </label>
        {#if importPreview.general.length === 0}
          <p class="meta">Same as now.</p>
        {:else}
          <ul class="change-list" class:dim={!importGeneral}>
            {#each importPreview.general as change (change.key)}
              <li><span>{change.label}</span><span class="change">{change.from} &rarr; {change.to}</span></li>
            {/each}
          </ul>
        {/if}
      </div>

      <div class="settings-section">
        <label class="checkbox-row">
          <input
            type="checkbox"
            data-testid="import-machine"
            bind:checked={importMachine}
            disabled={!importPreview.machineIncluded || importPreview.machine.length === 0}
          />
          <span><strong>Overwrite this computer's own settings</strong></span>
        </label>
        {#if !importPreview.machineIncluded}
          <p class="meta">This file has none (it was exported without them).</p>
        {:else if importPreview.machine.length === 0}
          <p class="meta">Same as now.</p>
        {:else}
          <p class="meta">Start with Windows, hotkey and the memory limit belong to one computer. Off unless you tick this.</p>
          <ul class="change-list" class:dim={!importMachine} data-testid="machine-changes">
            {#each importPreview.machine as change (change.key)}
              <li><span>{change.label}</span><span class="change">{change.from} &rarr; {change.to}</span></li>
            {/each}
          </ul>
        {/if}
      </div>

      {#if importError}
        <p class="error">{importError}</p>
      {/if}
      </div>
    </div>
  {:else if showOnboarding}
    <Onboarding ondone={finishOnboarding} />
  {:else if pickerBar}
    <div class="add-dialog switcher" role="dialog" aria-label="Choose a login" data-testid="login-picker">
      <div class="dialog-header">
        <h2>Which login for {pickerBar.host}?</h2>
        <button type="button" class="ghost" onclick={onFillBarDismiss}>Cancel</button>
      </div>
      <ul class="switcher-list" role="listbox" aria-label="Logins">
        {#each pickerBar.candidates as candidate (candidate.id)}
          <li role="option" aria-selected="false">
            <button
              type="button"
              class="switcher-row"
              data-testid="login-picker-row"
              onclick={() => onPickLogin(candidate.id)}
            >
              <span class="switcher-name">{candidate.title}</span>
              <span class="switcher-unread">{candidate.username ?? ''}</span>
            </button>
          </li>
        {/each}
      </ul>
    </div>
  {:else if showQuitConfirm}
    <div class="add-dialog" role="alertdialog" aria-label="Quit Pingilot" data-testid="quit-dialog">
      <div class="dialog-header">
        <h2>Quit Pingilot?</h2>
      </div>
      <p class="prompt-text">
        Every service stops and you will not get notifications until you start Pingilot again.
        Closing the window instead keeps it running in the tray.
      </p>
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
      <div class="actions">
        <button type="button" data-testid="quit-cancel" onclick={cancelQuit}>Cancel</button>
        <button type="button" class="danger" data-testid="quit-confirm" onclick={confirmQuit}>
          Quit
        </button>
      </div>
    </div>
  {:else if removeTarget}
    <div class="add-dialog" role="alertdialog" aria-label="Remove service" data-testid="remove-dialog">
      <div class="dialog-header">
        <h2>Remove {removeTarget.name}?</h2>
      </div>
      <p class="prompt-text">
        This takes <strong>{removeTarget.name}</strong> out of Pingilot. Its sign-in data stays on
        this computer, so adding the same service again may keep you signed in.
      </p>
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
      <div class="actions">
        <button type="button" data-testid="remove-cancel" onclick={cancelRemove}>Cancel</button>
        <button type="button" class="danger" data-testid="remove-confirm" onclick={confirmRemove}>
          Remove
        </button>
      </div>
    </div>
  {:else if currentPrompt}
    <div class="add-dialog" role="alertdialog" aria-label="Permission request" data-testid="permission-dialog">
      <div class="dialog-header">
        <h2>Permission request</h2>
      </div>
      <p class="prompt-text">
        <strong>{currentPrompt.serviceName}</strong> ({currentPrompt.origin}) asks to use
        <strong>{formatPermissionKind(currentPrompt.kind)}</strong>.
      </p>
      <label class="checkbox-row">
        <input type="checkbox" bind:checked={rememberPermission} />
        <span>Remember this decision</span>
      </label>
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
      <div class="actions">
        <button type="button" data-testid="perm-deny" onclick={() => answerPermissionPrompt(false)}>
          Deny
        </button>
        <button type="button" class="primary" data-testid="perm-allow" onclick={() => answerPermissionPrompt(true)}>
          Allow
        </button>
      </div>
    </div>
  {:else if settingsService}
    {#key settingsService.id}
      <ServiceSettingsScreen
        bind:this={serviceSettingsRef}
        initial={settingsService}
        workspaceName={settingsWorkspaceName}
        {workspaces}
        workspaceId={allServices.find((x) => x.id === settingsService?.id)?.workspaceId ?? ''}
        iconSvg={settingsIconSvg}
        onclose={closeServiceSettings}
        onchanged={refresh}
      />
    {/key}
  {:else if showSwitcher}
    <div class="add-dialog switcher" role="dialog" aria-label="Switch service" data-testid="switcher">
      <!-- svelte-ignore a11y_autofocus -->
      <input
        type="text"
        class="switcher-input"
        placeholder="Switch to..."
        aria-label="Switch to service"
        data-testid="switcher-input"
        autofocus
        autocomplete="off"
        bind:value={switcherQuery}
        oninput={updateSwitcher}
        onkeydown={onSwitcherKeydown}
      />
      {#if switcherRows.length === 0}
        <p class="meta">No matching service.</p>
      {:else}
        <ul class="switcher-list" role="listbox" aria-label="Services">
          {#each switcherRows as row, i (row.id)}
            <li role="option" aria-selected={i === switcherIndex}>
              <button
                type="button"
                class="switcher-row"
                class:selected={i === switcherIndex}
                data-testid="switcher-row"
                onmousemove={() => (switcherIndex = i)}
                onclick={() => pickSwitcher(row.id)}
              >
                <span class="switcher-name">{row.name}</span>
                {#if workspaces.length > 1}
                  <span class="switcher-workspace" data-testid="switcher-workspace">
                    {workspaceNames.get(row.workspaceId) ?? ''}
                  </span>
                {/if}
                {#if row.directCount + row.indirectCount > 0}
                  <span class="switcher-unread">{row.unreadLabel}</span>
                {/if}
              </button>
            </li>
          {/each}
        </ul>
      {/if}
    </div>
  {:else if showSettings && settings}
    <AppSettingsScreen
      bind:this={appSettingsRef}
      initial={settings}
      {services}
      {recipes}
      version={info?.version ?? null}
      tab={settingsTab}
      ontab={(id) => void selectSettingsTab(id)}
      onclose={() => toggleSettings(false)}
      onopenrecipes={onOpenRecipes}
      {configSection}
      {diagnosticsSection}
      {aboutSection}
    />
  {:else if unresponsiveService}
    <div class="add-dialog" role="alertdialog" aria-label="Not responding" data-testid="unresponsive-dialog">
      <div class="dialog-header">
        <h2>Not responding</h2>
      </div>
      <p class="prompt-text">
        <strong>{unresponsiveService.name}</strong> has stopped responding. You can wait for it to
        recover or reload it (unsaved input on that page is lost).
      </p>
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
      <div class="actions">
        <button
          type="button"
          data-testid="unresponsive-wait"
          onclick={() => onWait(unresponsiveService.id)}
        >
          Wait
        </button>
        <button
          type="button"
          class="primary"
          data-testid="unresponsive-reload"
          onclick={() => onReload(unresponsiveService.id)}
        >
          Reload
        </button>
      </div>
    </div>
  {:else if showAddForm}
    {#if selectedRecipe === null}
      <AddCatalog
        {recipes}
        services={allServices}
        onpick={pickRecipe}
        onclose={() => toggleAddForm(false)}
      />
    {:else}
      {@const picked = selectedRecipe}
      {#key picked === 'custom' ? 'custom' : picked.id}
        <ServiceSettingsScreen
          initial={newServiceDefaults(picked === 'custom' ? 'Custom Website' : picked.name)}
          iconSvg={picked === 'custom' ? null : picked.iconSvg}
          add={{
            recipeName: picked === 'custom' ? 'Custom Website' : picked.name,
            custom: picked === 'custom',
            hasTeamId: picked !== 'custom' && picked.hasTeamId,
            urlInputPrefix: picked === 'custom' ? null : picked.urlInputPrefix,
            urlInputSuffix: picked === 'custom' ? null : picked.urlInputSuffix,
            hasCustomUrl: picked !== 'custom' && picked.hasCustomUrl,
            workspaces,
            workspaceId: newWorkspaceId,
            existingCount: allServices.filter(
              (x) => x.recipeId === (picked === 'custom' ? 'custom' : picked.id),
            ).length,
            oncreate: createService,
            onback: () => (selectedRecipe = null),
            ondone: finishAdd,
          }}
          onclose={() => toggleAddForm(false)}
          onchanged={refresh}
        />
      {/key}
    {/if}
  {:else if crashedActive}
    <main class="empty crash" data-testid="crash-overlay">
      <h1>{crashedActive.name} stopped unexpectedly</h1>
      {#if crashedActive.crashLimited}
        <p>It crashed 3 times in 10 minutes, so automatic reloading has stopped.</p>
      {:else}
        <p>Reloading automatically...</p>
      {/if}
      <div class="actions">
        <button
          type="button"
          class="primary"
          data-testid="crash-reload"
          onclick={() => onReload(crashedActive.id)}
        >
          Reload now
        </button>
      </div>
    </main>
  {:else if services.length === 0 && workspaces.some((w) => !w.isActive && w.serviceCount > 0)}
    <main class="empty" data-testid="empty-workspace">
      <h1>{chipWorkspace?.name ?? 'This workspace'} is empty</h1>
      <p>Add a service to this workspace, or switch to another one.</p>
      <div class="actions">
        <button type="button" class="primary" onclick={() => toggleAddForm(true)}>
          Add service
        </button>
      </div>
    </main>
  {:else if services.length === 0}
    <main class="empty">
      <div class="empty-logo">
        <svg viewBox="0 0 24 24" aria-hidden="true">
          <path d="M12 2l2.2 6.8L21 11l-6.8 2.2L12 20l-2.2-6.8L3 11l6.8-2.2z" />
        </svg>
      </div>
      <h1>Welcome to Pingilot</h1>
      <p>Put all your web apps in one fast workspace.</p>
      <div class="actions">
        <button type="button" class="primary" onclick={() => toggleAddForm(true)}>
          Add your first service
        </button>
      </div>
      {#if info}
        <p class="meta">v{info.version}</p>
      {/if}
    </main>
  {/if}
</div>

{#snippet configSection()}
  <section class="gs-card" data-testid="config-section">
    <h3 class="gs-card-title">Config file</h3>
    {#if configLocation}
      <p class="gs-help gs-meta-path" data-testid="config-path">{configLocation.path}</p>
      {#if configLocation.warning}
        <p class="gs-error">{configLocation.warning}</p>
      {/if}
      {#if configLocation.source === 'flag'}
        <p class="gs-help">Set by the --config option; start without it to change it here.</p>
      {/if}
    {/if}
    <div class="gs-actions">
      <button type="button" class="gs-ghost" data-testid="export-config" onclick={onExportConfig}>Export...</button>
      <button type="button" class="gs-ghost" data-testid="import-config" onclick={onImportConfig}>Import...</button>
      <button
        type="button"
        class="gs-ghost"
        data-testid="move-config"
        disabled={configLocation?.source === 'flag'}
        onclick={onMoveConfig}
      >
        Move config file...
      </button>
      {#if configLocation && configLocation.source === 'pointer'}
        <button type="button" class="gs-ghost" onclick={onResetConfigLocation}>Use default location</button>
      {/if}
    </div>
    {#if moveConflict}
      <div class="gs-conflict" data-testid="move-conflict">
        <p class="gs-help">
          A file already exists at <span class="gs-meta-path">{moveConflict.path ?? configLocation?.defaultPath ?? 'the default location'}</span>{#if moveConflict.target.services !== null}
            with {moveConflict.target.services}
            {moveConflict.target.services === 1 ? 'service' : 'services'}{/if}.
        </p>
        {#if moveConflict.target.problem}
          <p class="gs-error">Pingilot cannot switch to it: {moveConflict.target.problem}.</p>
        {/if}
        <div class="gs-actions">
          <button
            type="button"
            class="gs-ghost"
            data-testid="move-use-existing"
            disabled={moveConflict.target.problem !== null}
            onclick={() => resolveMoveConflict('use_existing')}
          >
            Use that file (restarts)
          </button>
          <button
            type="button"
            class="gs-ghost"
            data-testid="move-replace"
            onclick={() => resolveMoveConflict('replace_with_current')}
          >
            Replace it with my current config
          </button>
          <button type="button" class="gs-ghost" onclick={() => (moveConflict = null)}>Cancel</button>
        </div>
        <p class="gs-help">
          Using it switches to its services and settings; your current config stays where it is as a
          backup. Replacing keeps the old file as config.old-&lt;time&gt;.json.
        </p>
      </div>
    {/if}
    <label class="gs-row">
      <span class="gs-row-text">
        <span class="gs-row-title">Include this computer's own settings</span>
        <span class="gs-row-hint">In the export file.</span>
      </span>
      <input type="checkbox" role="switch" class="gs-switch" bind:checked={exportMachine} />
    </label>
    <p class="gs-help">
      The file holds your services and settings, not your sign-ins, and is not encrypted: it lists
      your service addresses. To sync, move the config file into a folder that OneDrive, Dropbox or
      Syncthing already syncs.
    </p>
    {#if configNote}
      <p class="gs-help" data-testid="config-note">{configNote}</p>
    {/if}
  </section>
{/snippet}

{#snippet diagnosticsSection()}
  <section class="gs-card" data-testid="diagnostics-panel">
    <p class="gs-help">Memory is approximate: services can share a renderer process.</p>
    <div class="gs-table-wrap">
      <table class="gs-table">
        <thead>
          <tr>
            <th>Service</th><th>State</th><th>Memory</th><th>Unread</th><th>Idle</th><th>Crashes</th>
          </tr>
        </thead>
        <tbody>
          {#each diagnostics as row (row.id)}
            <tr>
              <td>{services.find((s) => s.id === row.id)?.name ?? row.recipeId}</td>
              <td>{row.state}</td>
              <td>{formatBytes(row.approxMemoryBytes)}</td>
              <td>{row.unread}</td>
              <td>{formatIdle(row.idleSecs)}</td>
              <td>{row.crashCount}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
    {#if modalError}
      <p class="gs-error">{modalError}</p>
    {/if}
    <div class="gs-actions">
      <button type="button" class="gs-save" data-testid="copy-diagnostics" onclick={copyDiagnostics}>
        {copied ? 'Copied' : 'Copy diagnostics'}
      </button>
    </div>
    <p class="gs-help">The copied text lists recipe types only, never names, URLs or page titles.</p>
  </section>
{/snippet}

{#snippet aboutSection()}
  <section class="gs-card">
    <h3 class="gs-card-title">Pingilot {info?.version ?? ''}</h3>
    <p class="gs-help">A fast workspace browser for Windows, built with Tauri and WebView2.</p>
    <p class="gs-help">
      Bundled service recipes are adapted from the Ferdium project and used under the MIT licence.
      Other third-party code is listed below.
    </p>
    <div class="gs-actions">
      <button type="button" class="gs-ghost" data-testid="check-update" onclick={onCheckUpdate}>
        Check for updates
      </button>
      {#if updateCheckMessage}
        <span class="gs-help" role="status">{updateCheckMessage}</span>
      {/if}
    </div>
    <div class="gs-actions">
      <button type="button" class="gs-ghost" data-testid="show-welcome-tour" onclick={replayOnboarding}>
        Show welcome tour
      </button>
    </div>
    <div class="gs-actions">
      <button type="button" class="gs-ghost" data-testid="show-licenses" onclick={toggleLicenses}>
        {licensesText === null ? 'Show third-party licences' : 'Hide third-party licences'}
      </button>
    </div>
    {#if licensesText !== null}
      <pre class="gs-pre" data-testid="licenses-text">{licensesText}</pre>
    {/if}
    {#if settingsError}
      <p class="gs-error">{settingsError}</p>
    {/if}
  </section>
{/snippet}

<style>
  .shell {
    display: grid;
    grid-template-columns: var(--rail-width) 1fr;
    height: 100vh;
  }

  /* ---- Rail ---------------------------------------------------------- */
  .rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    min-height: 0;
    padding: 10px 0;
    box-sizing: border-box;
    background: var(--rail-bg);
    border-right: 1px solid var(--border);
  }
  /* The folders scroll; the bar is hidden and the edges fade when there is more to see. */
  .rail-scroll {
    flex: 1;
    min-height: 0;
    width: 100%;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 8px 0;
    box-sizing: border-box;
    scrollbar-width: none;
  }
  .rail-scroll::-webkit-scrollbar {
    display: none;
  }
  .rail-scroll.fade-top {
    mask-image: linear-gradient(to bottom, transparent 0, #000 14px);
  }
  .rail-scroll.fade-bottom {
    mask-image: linear-gradient(to top, transparent 0, #000 14px);
  }
  .rail-scroll.fade-top.fade-bottom {
    mask-image: linear-gradient(to bottom, transparent 0, #000 14px, #000 calc(100% - 14px), transparent 100%);
  }
  /* One workspace: no folder chrome, just the services. */
  .flat {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
  }
  .flat-add {
    width: 44px;
    height: 44px;
    display: grid;
    place-items: center;
    padding: 0;
    border-radius: 13px;
    border: 1px dashed var(--border-strong);
    background: transparent;
    color: var(--muted);
    cursor: pointer;
  }
  .flat-add:hover {
    color: var(--text);
    border-color: var(--accent);
  }
  .flat-add svg {
    width: 20px;
    height: 20px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
  }
  .flat-add:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .switcher-workspace {
    margin-left: auto;
    padding-right: 8px;
    font-size: 11px;
    color: var(--muted);
  }
  .rail-divider {
    flex: none;
    width: 28px;
    height: 1px;
    margin: 8px 0;
    background: var(--border);
  }
  .rail-footer {
    flex: none;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
  }
  .rail-btn {
    position: relative;
    width: 44px;
    height: 34px;
    box-sizing: border-box;
    border-radius: 10px;
    border: 1px solid transparent;
    background: transparent;
    color: var(--muted);
    cursor: pointer;
    display: grid;
    place-items: center;
    padding: 0;
    transition:
      background-color var(--t) ease,
      color var(--t) ease;
  }
  .rail-badge {
    position: absolute;
    top: 0;
    right: 0;
    min-width: 16px;
    box-sizing: border-box;
    padding: 0 4px;
    border-radius: 999px;
    background: var(--accent);
    color: var(--accent-ink);
    font-size: 10px;
    font-weight: 700;
    line-height: 16px;
    text-align: center;
  }
  .rail-btn svg {
    width: 18px;
    height: 18px;
    fill: none;
    stroke: currentColor;
    stroke-width: 1.8;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .rail-btn:hover {
    background: var(--hover);
    color: var(--text);
  }
  .rail-btn.dnd-active {
    background: var(--accent-soft);
    color: var(--accent-strong);
  }
  /* Keyboard focus is always visible; mouse clicks don't draw a ring. */
  .rail-btn:focus-visible,
  .add-dialog button:focus-visible,
  .banner button:focus-visible,
  .settings-pane input:focus-visible,
  .add-dialog input:focus-visible,
  .empty button:focus-visible {
    outline: none;
    box-shadow: var(--ring);
  }

  /* ---- Empty and crash states ---------------------------------------- */
  .empty {
    display: grid;
    place-content: center;
    justify-items: center;
    gap: 6px;
    text-align: center;
    color: var(--muted);
    padding: 24px;
  }
  .empty-logo {
    width: 64px;
    height: 64px;
    border-radius: 20px;
    background: var(--accent-soft);
    display: grid;
    place-items: center;
    margin-bottom: 8px;
  }
  .empty-logo svg {
    width: 36px;
    height: 36px;
    fill: var(--accent);
  }
  .empty h1 {
    color: var(--text);
    margin: 0;
    font-size: 22px;
    font-weight: 650;
    letter-spacing: -0.01em;
  }
  .empty p {
    margin: 0;
    font-size: 14px;
  }
  .empty .actions {
    margin-top: 14px;
  }
  .meta {
    font-size: 12px;
    color: var(--muted);
    margin: 0;
    line-height: 1.4;
  }
  .crash .actions {
    justify-content: center;
    margin-top: 14px;
  }

  /* ---- Dialogs ------------------------------------------------------- */
  .add-dialog {
    align-self: start;
    justify-self: center;
    margin: 40px 24px;
    padding: 20px;
    background: var(--bg);
    border: 1px solid var(--border);
    border-radius: var(--radius-lg);
    box-shadow: var(--shadow);
    width: 460px;
    max-width: calc(100% - 48px);
    box-sizing: border-box;
    display: flex;
    flex-direction: column;
    gap: 14px;
    animation: pop var(--t-slow) ease-out;
  }
  @keyframes pop {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
    to {
      opacity: 1;
      transform: none;
    }
  }
  .dialog-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .dialog-header h2 {
    margin: 0;
    font-size: 16px;
    font-weight: 650;
    letter-spacing: -0.005em;
    color: var(--text);
  }
  .settings-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
  }
  .settings-section h3 {
    margin: 0;
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
  }
  .prompt-text {
    margin: 0;
    font-size: 14px;
    color: var(--text);
    line-height: 1.5;
  }
  .checkbox-row {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: 13px;
    color: var(--text);
    cursor: pointer;
  }
  .settings-pane input[type='checkbox'],
  .add-dialog input[type='checkbox'] {
    width: 16px;
    height: 16px;
    margin: 0;
    accent-color: var(--accent-strong);
    cursor: pointer;
  }

  /* ---- Add service --------------------------------------------------- */
  /* ---- Buttons ------------------------------------------------------- */
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .add-dialog button:not(.catalog-item),
  .banner button,
  .empty button {
    font: inherit;
    font-size: 13px;
    padding: 7px 14px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border);
    box-shadow: none;
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
    transition:
      background-color var(--t) ease,
      border-color var(--t) ease,
      color var(--t) ease;
  }
  .add-dialog button:not(.catalog-item):hover,
  .banner button:hover,
  .empty button:hover {
    background: var(--hover);
  }
  .add-dialog button.primary,
  .fillbar button.primary,
  .empty button.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .add-dialog button.primary:hover,
  .empty button.primary:hover {
    background: var(--accent-strong);
    border-color: var(--accent-strong);
  }
  .add-dialog button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .settings-screen {
    position: relative;
    display: flex;
    align-self: stretch;
    background: var(--bg);
    overflow: hidden;
  }
  .settings-nav {
    width: 168px;
    flex-shrink: 0;
    overflow-y: auto;
    border-right: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    padding: 0;
    background: var(--rail-bg);
  }
  .settings-nav-header {
    padding: 10px 12px 8px;
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.06em;
    text-transform: uppercase;
    color: var(--muted);
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }
  .settings-pane {
    flex: 1;
    overflow-y: auto;
    min-width: 0;
    padding: 20px 24px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .switcher {
    gap: 10px;
  }
  .switcher-input {
    font: inherit;
    font-size: 15px;
    padding: 10px 12px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--bg);
    color: var(--text);
  }
  .switcher-input:focus {
    outline: none;
    box-shadow: var(--ring);
  }
  .switcher-list {
    list-style: none;
    margin: 0;
    padding: 0;
    max-height: 320px;
    overflow: auto;
  }
  .add-dialog button.switcher-row {
    width: 100%;
    display: flex;
    justify-content: space-between;
    align-items: center;
    text-align: left;
    padding: 8px 10px;
    border: none;
    border-radius: var(--radius-md);
    background: transparent;
    color: var(--text);
  }
  .add-dialog button.switcher-row.selected {
    background: var(--accent-soft);
  }
  .switcher-unread {
    font-size: 12px;
    color: var(--muted);
  }
  .fillbar {
    position: absolute;
    left: var(--rail-width);
    right: 0;
    z-index: 4;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 0 12px 0 0;
    background: linear-gradient(90deg, var(--accent-soft), transparent 60%), var(--bg);
    border-bottom: 1px solid var(--border);
    border-left: 3px solid var(--accent);
    font-size: 13px;
  }
  .fillbar-lead {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    padding-left: 12px;
  }
  .fillbar-text {
    display: flex;
    align-items: baseline;
    gap: 8px;
    min-width: 0;
  }
  .fillbar-text strong {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .fillbar-count {
    color: var(--muted);
    white-space: nowrap;
  }
  .fillbar-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex: none;
    width: 24px;
    height: 24px;
    border-radius: 7px;
    background: var(--accent);
    color: var(--accent-ink);
    font-weight: 700;
  }
  .fillbar-icon.error {
    background: #d64545;
    color: #fff;
  }
  .fillbar-spinner {
    flex: none;
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 2px solid var(--accent-soft);
    border-top-color: var(--accent-strong);
    animation: fillbar-spin 0.8s linear infinite;
  }
  @keyframes fillbar-spin {
    to {
      transform: rotate(360deg);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .fillbar-spinner {
      animation-duration: 3s;
    }
  }
  .fillbar button {
    padding: 5px 12px;
    border: 0;
    border-radius: 7px;
    box-shadow: none;
    font: inherit;
    cursor: pointer;
  }
  .fillbar button.primary {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    font-weight: 600;
    transition: background-color 0.12s;
  }
  .fillbar button.primary:hover {
    background: var(--accent-strong);
  }
  .fillbar button:focus-visible {
    outline: none;
    box-shadow: var(--ring);
  }
  .fillbar kbd {
    font: inherit;
    font-size: 11px;
    font-weight: 500;
    padding: 1px 5px;
    border-radius: 4px;
    background: rgba(0, 0, 0, 0.12);
  }
  .fillbar .fillbar-close {
    background: transparent;
    color: var(--muted);
    font-size: 18px;
    line-height: 1;
    padding: 2px 8px;
  }
  .fillbar .fillbar-close:hover {
    background: var(--accent-soft);
    color: inherit;
  }
  .banner-actions {
    display: flex;
    gap: 8px;
  }
  .settings-nav-actions {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
  }
  .pane-title {
    margin: 0;
    font-size: 16px;
    font-weight: 650;
    letter-spacing: -0.005em;
    color: var(--text);
  }
  .import-url {
    display: block;
    word-break: break-all;
    user-select: text;
  }
  .import-list,
  .change-list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .change-list li {
    display: flex;
    justify-content: space-between;
    gap: 12px;
    font-size: 13px;
  }
  .change-list.dim {
    opacity: 0.5;
  }
  .change {
    font-variant-numeric: tabular-nums;
    color: var(--muted);
  }
  .tag {
    font-size: 11px;
    padding: 1px 6px;
    border-radius: 999px;
    border: 1px solid var(--border-strong);
    margin-left: 6px;
  }
  .tag-new {
    background: var(--accent-soft);
    border-color: var(--accent);
  }
  .warn {
    display: block;
    font-size: 12px;
    color: var(--danger);
  }
  .add-dialog button.danger {
    background: var(--danger-solid);
    border-color: var(--danger-solid);
    color: #fff;
    font-weight: 600;
  }
  .add-dialog button.danger:hover {
    background: var(--danger);
    border-color: var(--danger);
  }
  .add-dialog button.ghost {
    border-color: transparent;
    background: transparent;
    color: var(--muted);
    padding: 5px 8px;
  }
  .add-dialog button.ghost:hover {
    color: var(--text);
    background: var(--hover);
  }
  .error {
    color: var(--danger);
    background: var(--danger-bg);
    border-radius: var(--radius-sm);
    padding: 7px 10px;
    font-size: 12px;
    margin: 0;
  }

  /* ---- Banner -------------------------------------------------------- */
  .banner {
    position: absolute;
    top: 0;
    left: var(--rail-width);
    right: 0;
    z-index: 5;
    box-sizing: border-box;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 0 16px;
    background: var(--accent-soft);
    border-bottom: 1px solid var(--accent);
    color: var(--text);
    font-size: 13px;
  }
  .banner button {
    padding: 4px 10px;
  }

  /* ---- Diagnostics --------------------------------------------------- */
  @media (prefers-reduced-motion: reduce) {
    * {
      transition: none !important;
      animation: none !important;
    }
  }
</style>
