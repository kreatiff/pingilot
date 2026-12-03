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
  import IconPicker from './lib/IconPicker.svelte';
  import WorkspaceMenu from './lib/WorkspaceMenu.svelte';
  import {
    countLabel,
    otherUnread,
    workspaceColor,
    workspaceInitial,
  } from './lib/workspace';
  import { EMPTY_APPEARANCE, SWATCHES, fileToIconDataUrl, inkFor } from './lib/appearance';

  let info = $state<AppInfo | null>(null);
  let services = $state<ServiceSummary[]>([]);
  let workspaces = $state<WorkspaceSummary[]>([]);
  let allServices = $state<ServiceSummary[]>([]);
  let showWorkspaceMenu = $state(false);
  let newWorkspaceId = $state('');
  let newWorkspaceName = $state('');
  let recipes = $state<RecipeSummary[]>([]);
  let dnd = $state<DndStatus>({ enabled: false, schedule: null });
  let permissionPrompts = $state<PermissionPrompt[]>([]);
  let settingsService = $state<ServiceSettings | null>(null);
  let rememberPermission = $state(false);
  let modalError = $state<string | null>(null);

  let showAddForm = $state(false);
  let recipeSearch = $state('');
  let selectedRecipe = $state<RecipeSummary | 'custom' | null>(null);
  let newName = $state('');
  let newTeamId = $state('');
  let newUrl = $state('');
  let newNotifications = $state(true);
  let addError = $state<string | null>(null);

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
  const SERVICE_SETTINGS_TABS = [
    { id: 'notifications', label: 'Notifications' },
    { id: 'sleep', label: 'Sleep' },
    { id: 'appearance', label: 'Appearance' },
    { id: 'permissions', label: 'Permissions' },
  ] as const;
  let serviceSettingsTab = $state<(typeof SERVICE_SETTINGS_TABS)[number]['id']>('notifications');
  let showSettings = $state(false);
  let settings = $state<AppSettings | null>(null);
  let settingsTab = $state<(typeof SETTINGS_TABS)[number]['id']>('general');
  let settingsError = $state<string | null>(null);
  let hotkeyText = $state('');
  let hotkeyError = $state<string | null>(null);

  let removeTarget = $state<ServiceSummary | null>(null);
  let showQuitConfirm = $state(false);
  let newRulePattern = $state('');
  let newRuleService = $state('');
  let servicesEl = $state<HTMLElement | null>(null);
  let dragId = $state<string | null>(null);
  let dropIndex = $state<number | null>(null);
  let dragDy = $state(0);
  let dragStart: { id: string; y: number; moved: boolean } | null = null;
  let suppressClick = false;
  let modalOpenSent = false;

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
  const elsewhere = $derived(otherUnread(workspaces));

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

  async function toggleSwitcher(open: boolean) {
    showSwitcher = open;
    if (open) {
      showAddForm = false;
      settingsService = null;
      showSettings = false;
      removeTarget = null;
      showWorkspaceMenu = false;
      switcherQuery = '';
      allServices = await listAllServices();
      await updateSwitcher();
    }
    await syncModalState();
  }

  // ---- Workspaces ------------------------------------------------------------
  async function toggleWorkspaceMenu(open: boolean) {
    showWorkspaceMenu = open;
    if (open) {
      showAddForm = false;
      settingsService = null;
      showSettings = false;
      removeTarget = null;
      showSwitcher = false;
      workspaces = await listWorkspaces();
    }
    await syncModalState();
  }

  async function onSwitchWorkspace(id: string) {
    try {
      // Switch first: Rust re-shows the service area itself, so closing the menu
      // afterwards does not flash the previous service.
      await switchWorkspace(id);
    } catch (err) {
      modalError = String(err);
    }
    showWorkspaceMenu = false;
    await refresh();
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
      showAddForm ||
      settingsService !== null ||
      permissionPrompts.length > 0 ||
      unresponsiveService !== null ||
      removeTarget !== null ||
      showQuitConfirm ||
      importPreview !== null ||
      pickerBar !== null ||
      showSwitcher ||
      showWorkspaceMenu ||
      showSettings;
    if (want !== modalOpenSent) {
      modalOpenSent = want;
      await setModalOpen(want);
    }
  }

  async function refresh() {
    [services, workspaces] = await Promise.all([listServices(), listWorkspaces()]);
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
    await syncModalState();
    hideSplash();
    // Tell Rust the UI is up (it then shows the window). Not tied to a frame: a window that is
    // still hidden may not run animation frames.
    uiReady();

    unlisten = await onServiceEvents(refresh);
    unlistenWorkspaces = await onWorkspacesChanged(refresh);
    unlistenShortcut = await onShortcut(async (kind) => {
      if (kind === 'quick-switcher') {
        await toggleSwitcher(!showSwitcher);
      } else if (kind === 'settings') {
        await toggleSettings(true);
      } else if (kind === 'confirm-quit') {
        await openQuitConfirm();
      } else if (kind === 'activated') {
        // Rust already switched service and showed it; drop any open dialog.
        showWorkspaceMenu = false;
        showAddForm = false;
        settingsService = null;
        showSettings = false;
        modalError = null;
        modalOpenSent = false;
        await refresh();
      }
    });
    unlistenMenu = await onServiceMenuEvents(
      (id) => void openServiceSettings(id),
      async (id) => {
        const target = services.find((s) => s.id === id) ?? null;
        if (!target) return;
        showAddForm = false;
        settingsService = null;
        removeTarget = target;
        await syncModalState();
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
    else if (showWorkspaceMenu) void toggleWorkspaceMenu(false);
    else if (showSwitcher) void toggleSwitcher(false);
    else if (showSettings) void toggleSettings(false);
    else if (settingsService) void closeServiceSettings();
    else if (showAddForm) {
      if (selectedRecipe !== null) selectedRecipe = null;
      else void toggleAddForm(false);
    }
  }

  let showLogoPicker = $state(false);

  async function saveAppearance(next?: Partial<typeof EMPTY_APPEARANCE>) {
    if (!settingsService) return;
    modalError = null;
    try {
      const wanted = { ...settingsService.appearance, ...next };
      settingsService.appearance = await updateServiceAppearance(settingsService.id, wanted);
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function onPickIconFile(event: Event) {
    const input = event.currentTarget as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (!file) return;
    try {
      await saveAppearance({ image: await fileToIconDataUrl(file) });
    } catch (err) {
      modalError = `That file could not be used as an icon (${String(err)})`;
    }
  }

  async function toggleSettings(open: boolean) {
    showSettings = open;
    settingsError = null;
    hotkeyError = null;
    if (open) {
      showAddForm = false;
      showWorkspaceMenu = false;
      settingsService = null;
      try {
        settings = await getSettings();
        hotkeyText = settings.global_hotkey ?? '';
        hotkeyError = await getHotkeyStatus();
        await loadConfigLocation();
        opPathText = settings?.onepassword.op_path ?? '';
        if (settingsTab === 'diagnostics') await selectSettingsTab('diagnostics');
      } catch (err) {
        settingsError = String(err);
      }
    }
    await syncModalState();
  }

  /** Save the whole form; on failure show why and put the real values back. */
  async function saveSettings() {
    if (!settings) return;
    settingsError = null;
    try {
      settings = await updateSettings($state.snapshot(settings) as AppSettings);
      hotkeyText = settings.global_hotkey ?? '';
    } catch (err) {
      settingsError = String(err);
      settings = await getSettings();
      hotkeyText = settings.global_hotkey ?? '';
    }
  }

  // ---- Settings > Passwords (1Password) ----------------------------------
  let opPathText = $state('');
  let opDetected = $state<OpDetect | null>(null);
  let opBusy = $state(false);
  let opMessage = $state<string | null>(null);

  async function detectOp() {
    if (!settings) return;
    opBusy = true;
    opMessage = null;
    try {
      const typed = opPathText.trim();
      const detected = await opDetect(typed === '' ? null : typed);
      opDetected = detected;
      // Remember a typed path only once it is a working CLI.
      if (detected.supported && typed !== (settings.onepassword.op_path ?? '')) {
        settings.onepassword.op_path = typed === '' ? null : typed;
        await saveSettings();
      }
      const only = detected.accounts.length === 1 ? detected.accounts[0] : undefined;
      if (only && settings && !settings.onepassword.account_id) {
        settings.onepassword.account_id = only.id;
        await saveSettings();
      }
    } catch (err) {
      opMessage = String(err);
    } finally {
      opBusy = false;
    }
  }

  async function testOp() {
    opBusy = true;
    opMessage = 'Waiting for 1Password (approve with Windows Hello if asked)...';
    try {
      const count = await opTestConnection();
      opMessage = `Connected: ${count} login${count === 1 ? '' : 's'} found.`;
    } catch (err) {
      opMessage = String(err);
    } finally {
      opBusy = false;
    }
  }

  async function saveHotkey() {
    if (!settings) return;
    settings.global_hotkey = hotkeyText.trim() === '' ? null : hotkeyText;
    hotkeyError = null;
    await saveSettings();
    // Shown next to the field, not twice.
    hotkeyError = settingsError;
    settingsError = null;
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
    showAddForm = false;
    settingsService = null;
    showSettings = false;
    showSwitcher = false;
    removeTarget = null;
    showQuitConfirm = true;
    await syncModalState();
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

  // ---- Settings > Links and downloads ---------------------------------------
  async function addLinkRule() {
    if (!settings) return;
    const pattern = newRulePattern.trim();
    const serviceId = newRuleService || services[0]?.id;
    if (!pattern || !serviceId) return;
    settings.link_rules = [...settings.link_rules, { pattern, service_id: serviceId }];
    await saveSettings();
    if (!settingsError) newRulePattern = '';
  }

  async function removeLinkRule(index: number) {
    if (!settings) return;
    settings.link_rules = settings.link_rules.filter((_, i) => i !== index);
    await saveSettings();
  }

  async function pickDownloadFolder() {
    if (!settings) return;
    try {
      const dir = await chooseDownloadFolder();
      if (!dir) return;
      settings.downloads.dir = dir;
      await saveSettings();
    } catch (err) {
      settingsError = String(err);
    }
  }

  async function askForDownloadFolder() {
    if (!settings) return;
    settings.downloads.dir = null;
    await saveSettings();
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
    if (!service.enabled) return; // enable it from the right-click menu
    void onActivate(service.id);
  }

  function onServiceContextMenu(event: MouseEvent, id: string) {
    event.preventDefault();
    void showServiceMenu(id);
  }

  function focusOnMount(node: HTMLElement) {
    node.focus();
  }

  function initial(name: string): string {
    return name.trim().charAt(0).toUpperCase() || '?';
  }

  function svgDataUrl(svg: string): string {
    return `data:image/svg+xml;utf8,${encodeURIComponent(svg)}`;
  }

  // SPEC "UI shell": dimmed when Unloaded, a small moon when Suspended, a
  // warning mark when Crashed, greyed when Disabled.
  function stateBadge(service: ServiceSummary): string {
    if (!service.enabled) return '⏻';
    switch (service.state) {
      case 'suspended':
        return '🌙';
      case 'crashed':
        return '⚠';
      default:
        if (service.capturingMedia) return '🎙';
        if (service.audible) return '🔊';
        if (!service.notificationsEnabled) return '🔇';
        return '';
    }
  }

  function formatPermissionKind(kind: string): string {
    return kind.replace(/_/g, ' ');
  }

  async function toggleAddForm(open: boolean) {
    showAddForm = open;
    addError = null;
    if (open) {
      settingsService = null;
      showWorkspaceMenu = false;
      newWorkspaceId = workspaces.find((w) => w.isActive)?.id ?? workspaces[0]?.id ?? '';
      newWorkspaceName = '';
      recipeSearch = '';
      selectedRecipe = null;
      if (recipes.length === 0) {
        recipes = await listRecipes();
      }
    }
    await syncModalState();
  }

  function pickRecipe(choice: RecipeSummary | 'custom') {
    selectedRecipe = choice;
    addError = null;
    newName = choice === 'custom' ? '' : choice.name;
    newTeamId = '';
    newUrl = '';
    newNotifications = true;
  }

  async function onActivate(id: string) {
    if (showAddForm) {
      showAddForm = false;
      addError = null;
    }
    if (settingsService !== null) {
      settingsService = null;
      modalError = null;
    }
    showSettings = false;
    modalOpenSent = permissionPrompts.length > 0 || unresponsiveService !== null;
    await activateService(id);
    await refresh();
    await syncModalState();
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
    showSettings = false;
    showAddForm = false;
    settingsService = null;
    showSwitcher = false;
    removeTarget = null;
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

  async function onMoveConfig() {
    configNote = null;
    try {
      const path = await chooseConfigLocation();
      if (!path) return;
      configLocation = await setConfigLocation(path);
      configNote = `The config now lives in ${configLocation.path}. The old file was left where it was.`;
    } catch (err) {
      configNote = String(err);
    }
  }

  async function onResetConfigLocation() {
    configNote = null;
    try {
      configLocation = await setConfigLocation(null);
      configNote = 'The config is back in the default location.';
    } catch (err) {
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

  type SleepMode = 'default' | 'custom' | 'keep_alive';
  let sleepMode = $state<SleepMode>('default');
  let sleepSuspend = $state(5);
  let sleepHibernate = $state(60);

  function loadSleepFields(policy: ResourcePolicy) {
    if (typeof policy === 'object') {
      sleepMode = 'custom';
      sleepSuspend = policy.custom.suspend_min;
      sleepHibernate = policy.custom.hibernate_min;
    } else {
      sleepMode = policy;
      // Start the fields from the global timers so switching to Custom is a small edit.
      sleepSuspend = settings?.suspend_after_min ?? 5;
      sleepHibernate = settings?.hibernate_after_min ?? 60;
    }
  }

  async function saveSleep() {
    if (!settingsService) return;
    modalError = null;
    const wanted: ResourcePolicy =
      sleepMode === 'custom'
        ? {
            custom: {
              suspend_min: Math.round(Number(sleepSuspend)),
              hibernate_min: Math.round(Number(sleepHibernate)),
            },
          }
        : sleepMode;
    try {
      settingsService.resources = await updateServiceResources(settingsService.id, wanted);
    } catch (err) {
      modalError = String(err);
    }
  }

  async function openServiceSettings(id: string) {
    showAddForm = false;
    modalError = null;
    try {
      serviceSettingsTab = 'notifications';
      settingsService = await getServiceSettings(id);
      loadSleepFields(settingsService.resources);
      await syncModalState();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function closeServiceSettings() {
    settingsService = null;
    modalError = null;
    await syncModalState();
  }

  async function saveServiceNotifications() {
    if (!settingsService) return;
    modalError = null;
    try {
      await updateServiceNotifications(settingsService.id, settingsService.notifications);
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function saveServiceBadge() {
    if (!settingsService) return;
    modalError = null;
    try {
      await updateServiceBadge(settingsService.id, settingsService.showBadge);
      await refresh();
    } catch (err) {
      modalError = String(err);
    }
  }

  async function onResetPermissions() {
    if (!settingsService) return;
    modalError = null;
    try {
      settingsService = await resetServicePermissions(settingsService.id);
    } catch (err) {
      modalError = String(err);
    }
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

  async function onAddService(event: SubmitEvent) {
    event.preventDefault();
    if (!selectedRecipe) return;
    addError = null;
    try {
      let workspaceId = newWorkspaceId || null;
      if (newWorkspaceId === NEW_WORKSPACE) {
        workspaceId = await addWorkspace(newWorkspaceName, { icon: null, image: null, color: null });
      }
      const id = await addService({
        workspaceId,
        recipeId: selectedRecipe === 'custom' ? 'custom' : selectedRecipe.id,
        name: newName,
        teamId: selectedRecipe !== 'custom' && selectedRecipe.hasTeamId ? newTeamId : null,
        customUrl:
          selectedRecipe === 'custom' || selectedRecipe.hasCustomUrl ? newUrl : null,
        notificationsEnabled: newNotifications,
      });
      newName = '';
      newTeamId = '';
      newUrl = '';
      selectedRecipe = null;
      showAddForm = false;
      modalOpenSent = permissionPrompts.length > 0;
      await setModalOpen(false);
      await activateService(id);
      await refresh();
      await syncModalState();
    } catch (err) {
      addError = String(err);
    }
  }
</script>

<!--
  SPEC "UI shell": this webview fills the window and sits UNDER the service
  webviews, which cover everything right of the rail. Modals hide the active
  service webview so they can use the full window.
-->
<svelte:window onkeydown={onWindowKeydown} />

{#if showWorkspaceMenu}
  <WorkspaceMenu
    {workspaces}
    onclose={() => toggleWorkspaceMenu(false)}
    onswitch={onSwitchWorkspace}
    onchanged={refresh}
  />
{/if}

<div class="shell">
  <nav class="rail" aria-label="Services">
    {#if chipWorkspace}
      <button
        type="button"
        class="ws-chip"
        class:muted={workspaces.length < 2}
        data-testid="workspace-chip"
        title={`Workspace: ${chipWorkspace.name}`}
        aria-label={`Workspace: ${chipWorkspace.name}. Change workspace`}
        aria-haspopup="dialog"
        aria-expanded={showWorkspaceMenu}
        onclick={() => toggleWorkspaceMenu(!showWorkspaceMenu)}
      >
        {#if chipWorkspace.image}
          <span
            class="ws-chip-mark image"
            style:background={chipWorkspace.color ?? undefined}
            aria-hidden="true"
          >
            <img src={chipWorkspace.image} alt="" draggable="false" />
          </span>
        {:else if chipWorkspace.icon}
          <span
            class="ws-chip-mark emoji"
            style:background={chipWorkspace.color ?? undefined}
            aria-hidden="true"
          >
            {chipWorkspace.icon}
          </span>
        {:else}
          <span
            class="ws-chip-mark"
            style:background={chipWorkspace.color ?? workspaceColor(chipWorkspace.id)}
            style:color={inkFor(chipWorkspace.color)}
            aria-hidden="true"
          >
            {workspaceInitial(chipWorkspace.name)}
          </span>
        {/if}
        <svg class="ws-chevron" viewBox="0 0 24 24" aria-hidden="true">
          <path d="M7 10l5 5 5-5" />
        </svg>
        {#if workspaces.length > 1 && elsewhere.direct > 0}
          <span class="unread-badge" data-testid="workspace-chip-unread">
            {countLabel(elsewhere.direct)}
          </span>
        {:else if workspaces.length > 1 && elsewhere.indirect > 0}
          <span class="unread-dot" aria-hidden="true"></span>
        {/if}
      </button>
    {/if}
    <div class="services" bind:this={servicesEl}>
      {#each services as service, i (service.id)}
        <button
          type="button"
          class="service"
          class:active={service.active}
          class:dimmed={service.state === 'unloaded' || service.state === 'disabled'}
          class:disabled={!service.enabled}
          class:dragging={dragId === service.id}
          style:background={service.appearance.background ?? undefined}
          class:drop-before={dragId !== null && dragId !== service.id && dropIndex === i && i < dragFrom}
          class:drop-after={dragId !== null && dragId !== service.id && dropIndex === i && i > dragFrom}
          style:transform={dragId === service.id ? `translateY(${dragDy}px) scale(0.96)` : undefined}
          title={service.enabled ? service.name : `${service.name} (disabled)`}
          aria-label={service.name}
          aria-current={service.active ? 'true' : undefined}
          onclick={() => onServiceClick(service)}
          oncontextmenu={(e) => onServiceContextMenu(e, service.id)}
          onpointerdown={(e) => onServicePointerDown(e, service.id)}
          onpointermove={onServicePointerMove}
          onpointerup={onServicePointerUp}
          onpointercancel={onServicePointerUp}
        >
          {#if service.appearance.image}
            <img class="custom-icon" src={service.appearance.image} alt="" draggable="false" />
          {:else if service.appearance.text}
            <span class="avatar" style:color={inkFor(service.appearance.background)}>
              {service.appearance.text}
            </span>
          {:else if service.iconSvg}
            <img class="recipe-icon" src={svgDataUrl(service.iconSvg)} alt="" draggable="false" />
          {:else}
            <span class="avatar" style:color={inkFor(service.appearance.background)}>
              {initial(service.name)}
            </span>
          {/if}
          {#if service.directCount > 0}
            <span class="unread-badge">{service.unreadLabel}</span>
          {:else if service.indirectCount > 0}
            <span class="unread-dot" aria-hidden="true"></span>
          {/if}
          {#if stateBadge(service)}
            <span class="badge" aria-hidden="true">{stateBadge(service)}</span>
          {/if}
        </button>
      {/each}
    </div>
    <div class="rail-footer">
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
      <button
        class="add"
        type="button"
        title="Add service"
        aria-label="Add service"
        onclick={() => toggleAddForm(!showAddForm)}
      >
        <svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 5v14M5 12h14" /></svg>
      </button>
    </div>
  </nav>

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
    <div class="settings-screen" role="region" aria-label="Service settings" data-testid="service-settings-dialog">
      <button
        type="button"
        class="settings-close"
        aria-label="Close service settings"
        onclick={closeServiceSettings}
      >✕</button>
      <nav class="settings-nav" aria-label="Service settings sections">
        <div class="settings-nav-header">
          <span>{settingsService.name}</span>
        </div>
        <div role="tablist" aria-label="Service settings sections">
          {#each SERVICE_SETTINGS_TABS as tab (tab.id)}
            <button
              type="button"
              role="tab"
              class="settings-nav-item"
              class:selected={serviceSettingsTab === tab.id}
              aria-selected={serviceSettingsTab === tab.id}
              data-testid={`service-settings-tab-${tab.id}`}
              onclick={() => (serviceSettingsTab = tab.id)}
            >
              {tab.label}
            </button>
          {/each}
        </div>
      </nav>
      <div class="settings-pane" role="tabpanel">
      {#if serviceSettingsTab === 'notifications'}
      <div class="settings-section">
        <h3>Notifications</h3>
        <label class="checkbox-row">
          <input
            type="checkbox"
            bind:checked={settingsService.notifications.enabled}
            onchange={saveServiceNotifications}
          />
          <span>Enable notifications</span>
        </label>
        <label class="checkbox-row">
          <input
            type="checkbox"
            bind:checked={settingsService.notifications.sound}
            onchange={saveServiceNotifications}
          />
          <span>Play sound</span>
        </label>
        <label class="checkbox-row">
          <input
            type="checkbox"
            bind:checked={settingsService.notifications.showContent}
            onchange={saveServiceNotifications}
          />
          <span>Show message content in toast</span>
        </label>
        <label class="checkbox-row">
          <input
            type="checkbox"
            data-testid="show-badge"
            bind:checked={settingsService.showBadge}
            onchange={saveServiceBadge}
          />
          <span>Show unread count and dot</span>
        </label>
      </div>
      {/if}
      {#if serviceSettingsTab === 'sleep'}
      <div class="settings-section" data-testid="sleep-section">
        <h3>Sleep</h3>
        <label class="field">
          <span>When this service is in the background</span>
          <select bind:value={sleepMode} onchange={saveSleep} data-testid="sleep-mode">
            <option value="default">
              {settings?.sleep_enabled === false
                ? 'Use the global setting (sleep is off)'
                : `Use the global timers (${settings?.suspend_after_min ?? 5} / ${settings?.hibernate_after_min ?? 60} min)`}
            </option>
            <option value="custom">Use its own timers</option>
            <option value="keep_alive">Never sleep</option>
          </select>
        </label>
        {#if sleepMode === 'custom'}
          <label class="field">
            <span>Suspend after (minutes)</span>
            <input
              type="number"
              min="1"
              max="1440"
              bind:value={sleepSuspend}
              onchange={saveSleep}
              data-testid="sleep-suspend"
            />
          </label>
          <label class="field">
            <span>Unload after (minutes)</span>
            <input
              type="number"
              min="1"
              max="10080"
              bind:value={sleepHibernate}
              onchange={saveSleep}
              data-testid="sleep-hibernate"
            />
          </label>
        {/if}
        <small>
          {#if sleepMode === 'keep_alive'}
            Stays loaded and running, so it uses memory all the time.
          {:else if settingsService.notifications.enabled}
            Notifications are on, so the timers do not apply; only Battery saver puts it to
            sleep. Turn notifications off to use them.
          {:else}
            Suspended services pause until you open them. Unloaded ones reload when you open them.
          {/if}
        </small>
      </div>
      {/if}
      {#if serviceSettingsTab === 'appearance'}
      <div class="settings-section" data-testid="appearance-section">
        <h3>Appearance</h3>
        <div class="appearance-row">
          <div
            class="icon-preview"
            style:background={settingsService.appearance.background ?? undefined}
            aria-hidden="true"
          >
            {#if settingsService.appearance.image}
              <img src={settingsService.appearance.image} alt="" />
            {:else if settingsService.appearance.text}
              <span style:color={inkFor(settingsService.appearance.background)}>
                {settingsService.appearance.text}
              </span>
            {:else}
              <span style:color={inkFor(settingsService.appearance.background)}>
                {initial(settingsService.name)}
              </span>
            {/if}
          </div>
          <div class="appearance-fields">
            <label class="field">
              <span>Icon text or emoji</span>
              <input
                type="text"
                maxlength="8"
                placeholder="Letters or an emoji"
                data-testid="icon-text"
                bind:value={settingsService.appearance.text}
                onchange={() => saveAppearance()}
              />
            </label>
            <div class="field">
              <span>Picture</span>
              <div class="inline">
                <label class="file-button">
                  Choose image...
                  <input
                    type="file"
                    accept="image/png,image/jpeg,image/webp,image/gif"
                    data-testid="icon-file"
                    onchange={onPickIconFile}
                  />
                </label>
                <button
                  type="button"
                  data-testid="icon-logos"
                  aria-expanded={showLogoPicker}
                  onclick={() => (showLogoPicker = !showLogoPicker)}
                >
                  {showLogoPicker ? 'Hide logos' : 'Choose a logo...'}
                </button>
                {#if settingsService.appearance.image}
                  <button type="button" onclick={() => saveAppearance({ image: null })}>
                    Remove picture
                  </button>
                {/if}
              </div>
            </div>
          </div>
        </div>
        {#if showLogoPicker}
          <IconPicker
            background={settingsService.appearance.background}
            onpick={async (picked) => {
              await saveAppearance({ image: picked });
              showLogoPicker = false;
            }}
          />
        {/if}
        <div class="field">
          <span>Background</span>
          <div class="swatches" role="group" aria-label="Background colour">
            <button
              type="button"
              class="swatch none"
              class:selected={!settingsService.appearance.background}
              title="Default"
              aria-label="Default background"
              onclick={() => saveAppearance({ background: null })}
            ></button>
            {#each SWATCHES as swatch (swatch)}
              <button
                type="button"
                class="swatch"
                class:selected={settingsService.appearance.background === swatch}
                style:background={swatch}
                title={swatch}
                aria-label={`Background ${swatch}`}
                onclick={() => saveAppearance({ background: swatch })}
              ></button>
            {/each}
            <label class="swatch custom" title="Custom colour">
              <input
                type="color"
                aria-label="Custom background colour"
                value={settingsService.appearance.background ?? '#3b82f6'}
                onchange={(e) => saveAppearance({ background: e.currentTarget.value })}
              />
            </label>
          </div>
        </div>
        <div class="actions">
          <button
            type="button"
            disabled={!settingsService.appearance.text &&
              !settingsService.appearance.image &&
              !settingsService.appearance.background}
            onclick={() => saveAppearance({ ...EMPTY_APPEARANCE })}
          >
            Reset appearance
          </button>
        </div>
      </div>
      {/if}
      {#if serviceSettingsTab === 'permissions'}
      <div class="settings-section">
        <div class="dialog-header">
          <h3>Permissions</h3>
          <button
            type="button"
            data-testid="reset-permissions"
            disabled={Object.keys(settingsService.permissions).length === 0}
            onclick={onResetPermissions}
          >
            Reset permissions
          </button>
        </div>
        {#if Object.keys(settingsService.permissions).length === 0}
          <p class="meta">No saved permissions for this service.</p>
        {:else}
          <ul class="perm-list">
            {#each Object.entries(settingsService.permissions) as [kind, decision] (kind)}
              <li>
                <span>{formatPermissionKind(kind)}</span>
                <span class="perm-decision">{decision}</span>
              </li>
            {/each}
          </ul>
        {/if}
      </div>
      {/if}
      {#if modalError}
        <p class="error">{modalError}</p>
      {/if}
      </div>
    </div>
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
    <div class="settings-screen" role="region" aria-label="Settings" data-testid="settings-dialog">
      <button
        type="button"
        class="settings-close"
        aria-label="Close settings"
        onclick={() => toggleSettings(false)}
      >✕</button>
      <nav class="settings-nav" aria-label="Settings sections">
        <div class="settings-nav-header">
          <span>Settings</span>
        </div>
        <div role="tablist" aria-label="Settings sections">
          {#each SETTINGS_TABS as tab (tab.id)}
            <button
              type="button"
              role="tab"
              class="settings-nav-item"
              class:selected={settingsTab === tab.id}
              aria-selected={settingsTab === tab.id}
              data-testid={`settings-tab-${tab.id}`}
              onclick={() => void selectSettingsTab(tab.id)}
            >
              {tab.label}
            </button>
          {/each}
        </div>
      </nav>
      <div class="settings-pane" role="tabpanel">
          {#if settingsTab === 'general'}
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={settings.autostart} onchange={saveSettings} />
              <span>Start with Windows</span>
            </label>
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.start_minimized}
                onchange={saveSettings}
              />
              <span>Start hidden in the tray when launched at sign-in</span>
            </label>
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={settings.close_to_tray} onchange={saveSettings} />
              <span>Closing the window keeps Pingilot running in the tray</span>
            </label>
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.hardware_acceleration}
                onchange={saveSettings}
                data-testid="hardware-acceleration"
              />
              <span>Use hardware acceleration (restart Pingilot to apply)</span>
            </label>
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.media_keys}
                onchange={saveSettings}
                data-testid="media-keys"
              />
              <span>Let sites use the keyboard media keys (restart Pingilot to apply)</span>
            </label>
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.show_in_taskbar}
                onchange={saveSettings}
                data-testid="show-in-taskbar"
              />
              <span>Show Pingilot in the taskbar (off = tray only)</span>
            </label>
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.always_on_top}
                onchange={saveSettings}
                data-testid="always-on-top"
              />
              <span>Keep the window on top of other windows</span>
            </label>
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.window_title_follows_service}
                onchange={saveSettings}
              />
              <span>Show the active service in the window title</span>
            </label>
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.confirm_quit}
                onchange={saveSettings}
                data-testid="confirm-quit"
              />
              <span>Ask before quitting with Ctrl+Q</span>
            </label>
            <div class="config-section" data-testid="downloads-section">
              <h3>Downloads</h3>
              <p class="meta" data-testid="download-dir">
                {settings.downloads.dir ?? 'Ask where to save each file'}
              </p>
              <div class="actions config-actions">
                <button type="button" data-testid="pick-download-dir" onclick={pickDownloadFolder}>
                  Choose folder...
                </button>
                {#if settings.downloads.dir}
                  <button type="button" onclick={askForDownloadFolder}>Ask every time</button>
                {/if}
              </div>
              {#if settings.downloads.dir}
                <label class="checkbox-row">
                  <input
                    type="checkbox"
                    bind:checked={settings.downloads.open_folder_on_finish}
                    onchange={saveSettings}
                  />
                  <span>Show the file in its folder when the download finishes</span>
                </label>
                <label class="checkbox-row">
                  <input
                    type="checkbox"
                    bind:checked={settings.downloads.open_file_on_finish}
                    onchange={saveSettings}
                  />
                  <span>Open the file when it finishes</span>
                </label>
                <p class="meta">
                  Existing files are never overwritten. Only documents, images, audio, video and
                  archives are opened automatically, never programs or scripts.
                </p>
              {/if}
            </div>
            <div class="config-section" data-testid="config-section">
              <h3>Config file</h3>
              {#if configLocation}
                <p class="meta config-path" data-testid="config-path">{configLocation.path}</p>
                {#if configLocation.warning}
                  <p class="error">{configLocation.warning}</p>
                {/if}
                {#if configLocation.source === 'flag'}
                  <p class="meta">Set by the --config option; start without it to change it here.</p>
                {/if}
              {/if}
              <div class="actions config-actions">
                <button type="button" data-testid="export-config" onclick={onExportConfig}>
                  Export...
                </button>
                <button type="button" data-testid="import-config" onclick={onImportConfig}>
                  Import...
                </button>
                <button
                  type="button"
                  data-testid="move-config"
                  disabled={configLocation?.source === 'flag'}
                  onclick={onMoveConfig}
                >
                  Move config file...
                </button>
                {#if configLocation && configLocation.source === 'pointer'}
                  <button type="button" onclick={onResetConfigLocation}>Use default location</button>
                {/if}
              </div>
              <label class="checkbox-row">
                <input type="checkbox" bind:checked={exportMachine} />
                <span>Include this computer's own settings in the export</span>
              </label>
              <p class="meta">
                The file holds your services and settings, not your sign-ins, and is not encrypted:
                it lists your service addresses. To sync, move the config file into a folder that
                OneDrive, Dropbox or Syncthing already syncs.
              </p>
              {#if configNote}
                <p class="meta" data-testid="config-note">{configNote}</p>
              {/if}
            </div>
            <label class="field">
              <span>Theme</span>
              <select bind:value={settings.theme} onchange={saveSettings} data-testid="theme-select">
                <option value="system">Match Windows</option>
                <option value="light">Light</option>
                <option value="dark">Dark</option>
              </select>
              <small>Also tells web pages which scheme you prefer.</small>
            </label>
            <label class="field">
              <span>Show or hide Pingilot from anywhere</span>
              <div class="inline">
                <input
                  type="text"
                  placeholder="Off"
                  bind:value={hotkeyText}
                  onchange={saveHotkey}
                  data-testid="hotkey-input"
                />
                {#if hotkeyText}
                  <button
                    type="button"
                    onclick={() => {
                      hotkeyText = '';
                      void saveHotkey();
                    }}
                  >
                    Clear
                  </button>
                {/if}
              </div>
              <small>For example Ctrl+Alt+Space. Needs Ctrl, Alt or Win.</small>
              {#if hotkeyError}
                <span class="error">{hotkeyError}</span>
              {/if}
            </label>
          {:else if settingsTab === 'links'}
            <label class="field">
              <span>Pop-ups and links to other sites</span>
              <select
                bind:value={settings.default_links}
                onchange={saveSettings}
                data-testid="default-links"
              >
                <option value="default">Default: same-site pop-ups in Pingilot, other sites in your browser</option>
                <option value="always_internal">Open everything in a Pingilot window</option>
                <option value="always_external">Open everything in your browser</option>
                <option value="block_popups">Block pop-up windows (other sites still open in your browser)</option>
              </select>
              <small>Sign-in pop-ups (Google, Microsoft, Okta...) always work.</small>
            </label>
            <div class="config-section" data-testid="link-rules">
              <h3>Open links in a service</h3>
              <p class="meta">
                A link that would open in your browser opens in the chosen service instead. Use *
                as a wildcard, for example https://*.slack.com or https://github.com/acme/*. The
                first matching rule wins.
              </p>
              {#each settings.link_rules as rule, index (index)}
                <div class="inline rule-row" data-testid="link-rule">
                  <input
                    type="text"
                    bind:value={rule.pattern}
                    onchange={saveSettings}
                    aria-label="Link pattern"
                  />
                  <select bind:value={rule.service_id} onchange={saveSettings} aria-label="Service">
                    {#each services as svc (svc.id)}
                      <option value={svc.id}>{svc.name}</option>
                    {/each}
                  </select>
                  <button type="button" onclick={() => removeLinkRule(index)}>Remove</button>
                </div>
              {/each}
              {#if services.length > 0}
                <div class="inline rule-row">
                  <input
                    type="text"
                    placeholder="https://*.example.com"
                    bind:value={newRulePattern}
                    aria-label="New link pattern"
                    data-testid="new-rule-pattern"
                  />
                  <select bind:value={newRuleService} aria-label="Service for the new rule">
                    {#each services as svc (svc.id)}
                      <option value={svc.id}>{svc.name}</option>
                    {/each}
                  </select>
                  <button type="button" data-testid="add-rule" onclick={addLinkRule}>Add rule</button>
                </div>
              {:else}
                <p class="meta">Add a service first.</p>
              {/if}
            </div>
          {:else if settingsTab === 'notifications'}
            <label class="checkbox-row">
              <input type="checkbox" bind:checked={settings.flash_taskbar} onchange={saveSettings} />
              <span>Flash the taskbar when a muted notification arrives</span>
            </label>
            <label class="field">
              <span>Unread badge style</span>
              <select bind:value={settings.badge_style} onchange={saveSettings}>
                <option value="count">Number</option>
                <option value="dot">Dot</option>
              </select>
            </label>
            <p class="meta">
              Do Not Disturb is the bell in the rail. Each service has its own notification options
              in its settings.
            </p>
          {:else if settingsTab === 'passwords'}
            <label class="checkbox-row">
              <input
                type="checkbox"
                data-testid="op-enabled"
                bind:checked={settings.onepassword.enabled}
                onchange={saveSettings}
              />
              <span>Fill logins and one-time codes from 1Password</span>
            </label>
            <p class="meta">
              Fills only when you ask: press Ctrl+\ in a service, or use the Fill button that
              appears over a login page. It needs the 1Password CLI (<code>winget install
              AgileBits.1Password.CLI</code>) and "Integrate with 1Password CLI" turned on under
              Settings &gt; Developer in the 1Password app. Applies to pages loaded after you turn
              it on; reload an open service to pick it up.
            </p>
            <div class="field">
              <span>1Password CLI (op.exe)</span>
              <div class="inline">
                <input
                  type="text"
                  data-testid="op-path"
                  placeholder="Found automatically"
                  bind:value={opPathText}
                />
                <button type="button" data-testid="op-detect" disabled={opBusy} onclick={detectOp}>
                  Find
                </button>
              </div>
            </div>
            {#if opDetected}
              <p class="meta" data-testid="op-detected">
                {#if opDetected.found}
                  Found {opDetected.path}{opDetected.version ? `, version ${opDetected.version}` : ''}.
                {:else}
                  1Password CLI not found.
                {/if}
              </p>
              {#if opDetected.advice}
                <p class="error" data-testid="op-advice">{opDetected.advice}</p>
              {/if}
              {#if opDetected.accounts.length > 0}
                <label class="field">
                  <span>Account</span>
                  <select
                    data-testid="op-account"
                    bind:value={settings.onepassword.account_id}
                    onchange={saveSettings}
                  >
                    {#each opDetected.accounts as account (account.id)}
                      <option value={account.id}>{account.email} ({account.url})</option>
                    {/each}
                  </select>
                </label>
              {/if}
            {/if}
            <div class="actions config-actions">
              <button type="button" data-testid="op-test" disabled={opBusy} onclick={testOp}>
                Test connection
              </button>
            </div>
            {#if opMessage}
              <p class="meta" data-testid="op-message">{opMessage}</p>
            {/if}
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.onepassword.submit_after_fill}
                onchange={saveSettings}
              />
              <span>Submit the form after filling (off by default)</span>
            </label>
            <p class="meta">
              Passkeys need no setup here: on Windows 11 with the November 2025 update and the
              Microsoft Store build of 1Password, set 1Password as the passkey provider under
              Settings &gt; Accounts &gt; Passkeys &gt; Advanced options.
            </p>
          {:else if settingsTab === 'performance'}
            <label class="checkbox-row">
              <input
                type="checkbox"
                bind:checked={settings.sleep_enabled}
                onchange={saveSettings}
                data-testid="sleep-enabled"
              />
              <span>Put background services to sleep</span>
            </label>
            <small>
              Off keeps every service running. A service can still use its own timers (right-click
              it &gt; Settings). Battery saver and the memory limit are separate.
            </small>
            <label class="field">
              <span>Suspend background services after (minutes)</span>
              <input
                type="number"
                min="1"
                max="1440"
                bind:value={settings.suspend_after_min}
                onchange={saveSettings}
                disabled={!settings.sleep_enabled}
                data-testid="suspend-input"
              />
            </label>
            <label class="field">
              <span>Unload suspended services after (minutes)</span>
              <input
                type="number"
                min="1"
                max="10080"
                bind:value={settings.hibernate_after_min}
                onchange={saveSettings}
                disabled={!settings.sleep_enabled}
              />
            </label>
            <label class="field">
              <span>Battery saver</span>
              <select bind:value={settings.battery_saver} onchange={saveSettings}>
                <option value="off">Off</option>
                <option value="on_battery">Only on battery</option>
                <option value="on">Always</option>
              </select>
              <small>Puts services that need notifications to sleep in short cycles.</small>
            </label>
            <label class="field">
              <span>Memory limit (MB, empty for none)</span>
              <input
                type="number"
                min="256"
                step="256"
                placeholder="No limit"
                bind:value={settings.memory_cap_mb}
                onchange={saveSettings}
              />
              <small>Past this, the least recently used background services are unloaded.</small>
            </label>
          {:else if settingsTab === 'diagnostics'}
            <div data-testid="diagnostics-panel">
              <p class="meta">Memory is approximate: services can share a renderer process.</p>
              <div class="diag-scroll">
              <table class="diag-table">
                <thead>
                  <tr>
                    <th>Service</th><th>State</th><th>Memory</th><th>Unread</th><th>Idle</th><th>Crashes</th>
                  </tr>
                </thead>
                <tbody>
                  {#each diagnostics as row (row.id)}
                    <tr>
                      <td>{services.find((s) => s.id === row.id)?.name ?? row.recipeId}</td>
                      <td><span class="pill {row.state}">{row.state}</span></td>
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
                <p class="error">{modalError}</p>
              {/if}
              <div class="actions">
                <button type="button" class="primary" data-testid="copy-diagnostics" onclick={copyDiagnostics}>
                  {copied ? 'Copied' : 'Copy diagnostics'}
                </button>
              </div>
              <p class="meta">The copied text lists recipe types only, never names, URLs or page titles.</p>
            </div>
          {:else if settingsTab === 'recipes'}
            <ul class="perm-list recipe-list">
              {#each recipes as recipe (recipe.id)}
                <li>
                  <span class="recipe-name">
                    <img src={svgDataUrl(recipe.iconSvg)} alt="" draggable="false" />
                    {recipe.name}
                  </span>
                  <span class="perm-decision">{recipe.id}</span>
                </li>
              {/each}
            </ul>
            <div class="actions">
              <button type="button" onclick={onOpenRecipes}>Open recipes folder</button>
            </div>
            <p class="meta">
              Drop a recipe folder in there and restart to add your own services to the catalog.
            </p>
          {:else}
            <div class="about">
              <h3>Pingilot {info?.version ?? ''}</h3>
              <p class="meta">A fast workspace browser for Windows, built with Tauri and WebView2.</p>
              <p class="meta">
                Bundled service recipes are adapted from the Ferdium project and used under the MIT
                licence. Other third-party code is listed below.
              </p>
              <div class="actions">
                <button type="button" data-testid="check-update" onclick={onCheckUpdate}>
                  Check for updates
                </button>
                {#if updateCheckMessage}
                  <span class="meta" role="status">{updateCheckMessage}</span>
                {/if}
              </div>
              <div class="actions">
                <button type="button" data-testid="show-licenses" onclick={toggleLicenses}>
                  {licensesText === null ? 'Show third-party licences' : 'Hide third-party licences'}
                </button>
              </div>
              {#if licensesText !== null}
                <pre class="licenses" data-testid="licenses-text">{licensesText}</pre>
              {/if}
            </div>
          {/if}
      </div>
      {#if settingsError}
        <p class="error">{settingsError}</p>
      {/if}
    </div>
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
    <div class="add-dialog" role="dialog" aria-label="Add service">
      {#if selectedRecipe === null}
        <div class="dialog-header">
          <h2>Add service</h2>
          <button type="button" class="ghost" onclick={() => toggleAddForm(false)}>Close</button>
        </div>
        <input
          class="search"
          type="search"
          bind:value={recipeSearch}
          placeholder="Search services..."
          aria-label="Search services"
          use:focusOnMount
        />
        <div class="catalog">
          {#each filteredRecipes as recipe (recipe.id)}
            <button type="button" class="catalog-item" onclick={() => pickRecipe(recipe)}>
              <img class="catalog-icon" src={svgDataUrl(recipe.iconSvg)} alt="" />
              <span>{recipe.name}</span>
            </button>
          {/each}
          <button type="button" class="catalog-item" onclick={() => pickRecipe('custom')}>
            <span class="catalog-custom">+</span>
            <span>Custom Website</span>
          </button>
        </div>
      {:else}
        <form class="add-form" onsubmit={onAddService}>
          <div class="dialog-header">
            <button type="button" class="ghost" onclick={() => (selectedRecipe = null)}>← Back</button>
            <h2>{selectedRecipe === 'custom' ? 'Custom Website' : selectedRecipe.name}</h2>
          </div>
          <label>
            Name
            <input type="text" bind:value={newName} required placeholder="My service" />
          </label>
          {#if selectedRecipe !== 'custom' && selectedRecipe.hasTeamId}
            <label>
              Team ID
              <div class="team-row">
                {#if selectedRecipe.urlInputPrefix}
                  <span class="affix">{selectedRecipe.urlInputPrefix}</span>
                {/if}
                <input type="text" bind:value={newTeamId} required placeholder="acme" />
                {#if selectedRecipe.urlInputSuffix}
                  <span class="affix">{selectedRecipe.urlInputSuffix}</span>
                {/if}
              </div>
            </label>
          {/if}
          {#if selectedRecipe === 'custom' || selectedRecipe.hasCustomUrl}
            <label>
              URL
              <input
                type="url"
                bind:value={newUrl}
                required={selectedRecipe === 'custom'}
                placeholder="https://example.com"
              />
            </label>
          {/if}
          <label>
            Workspace
            <select bind:value={newWorkspaceId} data-testid="add-workspace">
              {#each workspaces as ws (ws.id)}
                <option value={ws.id}>{ws.icon ? `${ws.icon} ` : ''}{ws.name}</option>
              {/each}
              <option value={NEW_WORKSPACE}>+ New workspace...</option>
            </select>
          </label>
          {#if newWorkspaceId === NEW_WORKSPACE}
            <label>
              New workspace name
              <input
                type="text"
                bind:value={newWorkspaceName}
                required
                maxlength="50"
                placeholder="Work"
                data-testid="add-workspace-name"
              />
            </label>
          {/if}
          <label class="checkbox">
            <input type="checkbox" bind:checked={newNotifications} />
            <span>Enable notifications</span>
          </label>
          {#if addError}
            <p class="error">{addError}</p>
          {/if}
          <div class="actions">
            <button type="button" onclick={() => toggleAddForm(false)}>Cancel</button>
            <button type="submit" class="primary">Add</button>
          </div>
        </form>
      {/if}
    </div>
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
    gap: 10px;
    padding: 14px 0 12px;
    background: var(--rail-bg);
    border-right: 1px solid var(--border);
  }
  .ws-chip {
    position: relative;
    flex: none;
    width: 46px;
    height: 34px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 1px;
    padding: 0;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--bg);
    color: var(--muted);
    cursor: pointer;
    transition:
      background-color var(--t) ease,
      border-color var(--t) ease,
      opacity var(--t) ease;
  }
  .ws-chip:hover,
  .ws-chip[aria-expanded='true'] {
    background: var(--hover);
    border-color: var(--border-strong);
  }
  /* With one workspace the chip only advertises that workspaces exist. */
  .ws-chip.muted {
    opacity: 0.6;
  }
  .ws-chip.muted:hover {
    opacity: 1;
  }
  .ws-chip-mark {
    width: 22px;
    height: 22px;
    display: grid;
    place-items: center;
    border-radius: 7px;
    color: #fff;
    font-size: 12px;
    font-weight: 650;
    pointer-events: none;
  }
  .ws-chip-mark.image {
    padding: 3px;
    box-sizing: border-box;
  }
  .ws-chip-mark.image img {
    width: 100%;
    height: 100%;
    object-fit: contain;
  }
  .ws-chip-mark.emoji {
    font-size: 16px;
    line-height: 1;
  }
  .ws-chevron {
    width: 12px;
    height: 12px;
    fill: none;
    stroke: currentColor;
    stroke-width: 2;
    stroke-linecap: round;
    stroke-linejoin: round;
  }
  .switcher-workspace {
    margin-left: auto;
    padding-right: 8px;
    font-size: 11px;
    color: var(--muted);
  }
  .services {
    flex: 1;
    min-height: 0;
    width: 100%;
    display: flex;
    flex-direction: column;
    gap: 8px;
    align-items: center;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 6px 0;
    scrollbar-width: thin;
  }
  .service {
    position: relative;
    flex: none;
    width: 42px;
    height: 42px;
    border-radius: 12px;
    border: 1px solid var(--border);
    background: var(--bg);
    color: var(--text);
    cursor: pointer;
    display: grid;
    place-items: center;
    padding: 0;
    transition:
      background-color var(--t) ease,
      border-color var(--t) ease,
      transform var(--t) ease,
      opacity var(--t) ease;
  }
  .service:hover {
    background: var(--hover);
    transform: translateY(-1px);
  }
  .service:active {
    transform: none;
  }
  .service.active {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  /* Active marker on the rail's inner edge. */
  .service.active::before {
    content: '';
    position: absolute;
    left: -11px;
    top: 9px;
    bottom: 9px;
    width: 3px;
    border-radius: 0 3px 3px 0;
    background: var(--accent);
  }
  .service.dimmed {
    opacity: 0.5;
  }
  .service.dimmed:hover {
    opacity: 0.8;
  }
  .service.disabled {
    filter: grayscale(1);
    cursor: default;
  }
  .service.dragging {
    opacity: 0.85;
    cursor: grabbing;
    z-index: 2;
    box-shadow: var(--shadow);
    transition: none;
  }
  /* Insertion marker in the gap where the dragged icon will land. */
  .service.drop-before::after,
  .service.drop-after::after {
    content: '';
    position: absolute;
    left: 2px;
    right: 2px;
    height: 3px;
    border-radius: 3px;
    background: var(--accent-strong);
    box-shadow: 0 0 0 2px var(--accent-soft);
  }
  .service.drop-before::after {
    top: -7px;
  }
  .service.drop-after::after {
    bottom: -7px;
  }
  .service {
    touch-action: none;
    user-select: none;
  }
  .custom-icon {
    width: 30px;
    height: 30px;
    display: block;
    border-radius: 7px;
    object-fit: cover;
    pointer-events: none;
    -webkit-user-drag: none;
  }
  .recipe-icon {
    width: 24px;
    height: 24px;
    display: block;
    /* The button must be the pointer target: a draggable <img> starts a native
       drag, which cancels the pointer events the reorder relies on. */
    pointer-events: none;
    -webkit-user-drag: none;
  }
  .avatar {
    pointer-events: none;
    font-weight: 600;
    font-size: 16px;
  }
  .unread-badge {
    position: absolute;
    top: -5px;
    right: -6px;
    min-width: 16px;
    height: 16px;
    box-sizing: border-box;
    padding: 0 4px;
    border-radius: 999px;
    background: var(--danger-solid);
    color: #fff;
    font-size: 10px;
    font-weight: 700;
    line-height: 16px;
    text-align: center;
    box-shadow: 0 0 0 2px var(--rail-bg);
  }
  .unread-dot {
    position: absolute;
    top: -3px;
    right: -3px;
    width: 10px;
    height: 10px;
    border-radius: 999px;
    background: var(--danger-solid);
    box-shadow: 0 0 0 2px var(--rail-bg);
  }
  .badge {
    position: absolute;
    bottom: -5px;
    right: -5px;
    width: 16px;
    height: 16px;
    display: grid;
    place-items: center;
    border-radius: 999px;
    background: var(--rail-bg);
    border: 1px solid var(--border);
    font-size: 9px;
    line-height: 1;
  }
  .rail-footer {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 4px;
    padding-top: 8px;
    border-top: 1px solid var(--border);
    width: 40px;
  }
  .rail-btn {
    width: 36px;
    height: 34px;
    border-radius: 9px;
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
  .rail-btn svg,
  .add svg {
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
  .add {
    width: 42px;
    height: 42px;
    margin-top: 4px;
    border-radius: 12px;
    border: 1px dashed var(--border-strong);
    background: transparent;
    color: var(--muted);
    cursor: pointer;
    display: grid;
    place-items: center;
    padding: 0;
    transition:
      border-color var(--t) ease,
      color var(--t) ease,
      background-color var(--t) ease;
  }
  .add svg {
    width: 20px;
    height: 20px;
  }
  .add:hover {
    border-color: var(--accent);
    color: var(--accent-strong);
    background: var(--accent-soft);
  }

  /* Keyboard focus is always visible; mouse clicks don't draw a ring. */
  .service:focus-visible,
  .ws-chip:focus-visible,
  .rail-btn:focus-visible,
  .add:focus-visible,
  .catalog-item:focus-visible,
  .settings-pane button:focus-visible,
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
  .perm-list {
    list-style: none;
    padding: 0;
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
  }
  .perm-list li {
    display: flex;
    justify-content: space-between;
    padding: 7px 10px;
    border-radius: var(--radius-sm);
    background: var(--rail-bg);
    text-transform: capitalize;
  }
  .perm-decision {
    color: var(--muted);
  }

  /* ---- Add service --------------------------------------------------- */
  .search,
  .add-form input:not([type='checkbox']) {
    font: inherit;
    font-size: 14px;
    padding: 8px 11px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--bg);
    color: var(--text);
    min-width: 0;
    transition: border-color var(--t) ease;
  }
  .search:hover,
  .add-form input:not([type='checkbox']):hover {
    border-color: var(--muted);
  }
  .search:focus,
  .add-form input:not([type='checkbox']):focus {
    border-color: var(--accent-strong);
  }
  .add-form input:not([type='checkbox']) {
    flex: 1;
  }
  .catalog {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 8px;
    max-height: 340px;
    overflow-y: auto;
    padding: 2px;
  }
  .catalog-item {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    padding: 14px 8px 12px;
    border: 1px solid var(--border);
    border-radius: 10px;
    background: var(--rail-bg);
    color: var(--text);
    font: inherit;
    font-size: 12px;
    cursor: pointer;
    text-align: center;
    transition:
      border-color var(--t) ease,
      background-color var(--t) ease,
      transform var(--t) ease;
  }
  .catalog-item:hover {
    border-color: var(--accent);
    background: var(--accent-soft);
    transform: translateY(-1px);
  }
  .catalog-icon {
    width: 30px;
    height: 30px;
  }
  .catalog-custom {
    width: 30px;
    height: 30px;
    display: grid;
    place-items: center;
    font-size: 22px;
    color: var(--muted);
  }
  .add-form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .add-form label {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--muted);
  }
  .add-form label.checkbox {
    flex-direction: row;
    align-items: center;
    gap: 10px;
    font-size: 13px;
    font-weight: 400;
    color: var(--text);
    cursor: pointer;
  }
  .team-row {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .affix {
    font-size: 13px;
    color: var(--muted);
  }

  /* ---- Buttons ------------------------------------------------------- */
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .settings-pane button:not(.swatch),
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
  .settings-pane button:not(.swatch):hover,
  .add-dialog button:not(.catalog-item):hover,
  .banner button:hover,
  .empty button:hover {
    background: var(--hover);
  }
  .settings-pane button.primary,
  .add-dialog button.primary,
  .fillbar button.primary,
  .empty button.primary {
    background: var(--accent);
    border-color: var(--accent);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .settings-pane button.primary:hover,
  .add-dialog button.primary:hover,
  .empty button.primary:hover {
    background: var(--accent-strong);
    border-color: var(--accent-strong);
  }
  .settings-pane button:disabled,
  .add-dialog button:disabled {
    opacity: 0.45;
    cursor: default;
  }
  .appearance-row {
    display: flex;
    gap: 14px;
    align-items: flex-start;
  }
  .appearance-fields {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  .icon-preview {
    flex: none;
    width: 56px;
    height: 56px;
    border-radius: 14px;
    border: 1px solid var(--border);
    background: var(--bg);
    display: grid;
    place-items: center;
    overflow: hidden;
    font-size: 24px;
    font-weight: 600;
  }
  .icon-preview img {
    width: 40px;
    height: 40px;
    border-radius: 9px;
    object-fit: cover;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12px;
    font-weight: 500;
    color: var(--muted);
  }
  .field input[type='text'] {
    font: inherit;
    font-size: 14px;
    padding: 7px 10px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--bg);
    color: var(--text);
    min-width: 0;
  }
  .field .inline {
    display: flex;
    gap: 8px;
    align-items: center;
    flex-wrap: wrap;
  }
  .file-button {
    position: relative;
    display: inline-block;
    font-size: 13px;
    font-weight: 400;
    color: var(--text);
    padding: 7px 14px;
    border-radius: var(--radius-md);
    border: 1px solid var(--border-strong);
    background: var(--bg);
    cursor: pointer;
  }
  .file-button:hover {
    background: var(--hover);
  }
  .file-button:focus-within {
    box-shadow: var(--ring);
  }
  .file-button input {
    position: absolute;
    inset: 0;
    opacity: 0;
    cursor: pointer;
    width: 100%;
  }
  .swatches {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    align-items: center;
  }
  .settings-screen {
    position: relative;
    display: flex;
    align-self: stretch;
    background: var(--bg);
    overflow: hidden;
  }
  .settings-close {
    position: absolute;
    top: 10px;
    right: 12px;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    border: none;
    background: transparent;
    color: var(--muted);
    font-size: 13px;
    cursor: pointer;
    display: grid;
    place-items: center;
    padding: 0;
    z-index: 1;
    transition: background-color var(--t) ease, color var(--t) ease;
  }
  .settings-close:hover {
    background: var(--hover);
    color: var(--text);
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
  .settings-nav-item {
    text-align: left;
    border: none;
    background: transparent;
    color: var(--muted);
    padding: 8px 14px;
    font: inherit;
    font-size: 13px;
    cursor: pointer;
    width: 100%;
    border-radius: 0;
  }
  .settings-nav-item:hover {
    background: var(--hover);
    color: var(--text);
  }
  .settings-nav-item.selected {
    background: var(--accent-soft);
    color: var(--text);
    font-weight: 600;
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
  .field select,
  .field input[type='number'] {
    font: inherit;
    font-size: 14px;
    padding: 7px 10px;
    border: 1px solid var(--border-strong);
    border-radius: var(--radius-md);
    background: var(--bg);
    color: var(--text);
    min-width: 0;
  }
  .field small {
    font-size: 12px;
    font-weight: 400;
    color: var(--muted);
  }
  .field .inline input {
    flex: 1;
  }
  .recipe-list {
    max-height: 220px;
    overflow-y: auto;
  }
  .recipe-name {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    text-transform: none;
  }
  .recipe-name img {
    width: 18px;
    height: 18px;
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
  .config-section {
    margin-top: 14px;
    padding-top: 14px;
    border-top: 1px solid var(--border);
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .config-path {
    word-break: break-all;
    user-select: text;
  }
  .config-actions {
    justify-content: flex-start;
    flex-wrap: wrap;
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
  .licenses {
    margin: 10px 0 0;
    max-height: 220px;
    overflow: auto;
    padding: 10px;
    border: 1px solid var(--border);
    border-radius: var(--radius-md);
    background: var(--bg);
    font-size: 11px;
    line-height: 1.4;
    white-space: pre-wrap;
    user-select: text;
  }
  .about h3 {
    margin: 0 0 6px;
    font-size: 16px;
    text-transform: none;
    letter-spacing: 0;
    color: var(--text);
  }
  .about p {
    margin: 0 0 8px;
  }
  .settings-pane button.swatch {
    width: 26px;
    height: 26px;
    padding: 0;
    border-radius: 999px;
    border: 1px solid var(--border-strong);
  }
  .settings-pane button.swatch.none {
    background:
      linear-gradient(135deg, transparent 45%, var(--muted) 45%, var(--muted) 55%, transparent 55%),
      var(--bg);
  }
  .settings-pane button.swatch.selected {
    box-shadow: 0 0 0 2px var(--bg), 0 0 0 4px var(--accent-strong);
  }
  .swatch.custom {
    position: relative;
    display: block;
    width: 26px;
    height: 26px;
    box-sizing: border-box;
    border-radius: 999px;
    border: 1px solid var(--border-strong);
    background: conic-gradient(#ef4444, #f2b544, #22c55e, #06b6d4, #8b5cf6, #ec4899, #ef4444);
    cursor: pointer;
    overflow: hidden;
  }
  .swatch.custom:focus-within {
    box-shadow: var(--ring);
  }
  .swatch.custom input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    opacity: 0;
    cursor: pointer;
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
  .diag-scroll {
    overflow-x: auto;
  }
  .diag-table {
    width: 100%;
    border-collapse: collapse;
    font-size: 13px;
    font-variant-numeric: tabular-nums;
  }
  .diag-table th,
  .diag-table td {
    text-align: left;
    padding: 8px 10px;
    border-bottom: 1px solid var(--border);
  }
  .diag-table th {
    color: var(--muted);
    font-size: 11px;
    font-weight: 650;
    letter-spacing: 0.05em;
    text-transform: uppercase;
  }
  .diag-table tbody tr:hover {
    background: var(--hover);
  }
  .diag-table td:nth-child(n + 3),
  .diag-table th:nth-child(n + 3) {
    text-align: right;
  }
  .pill {
    display: inline-block;
    padding: 1px 8px;
    border-radius: 999px;
    font-size: 11px;
    font-weight: 600;
    background: var(--rail-bg);
    color: var(--muted);
    border: 1px solid var(--border);
    text-transform: capitalize;
  }
  .pill.active {
    background: var(--ok-bg);
    color: var(--ok);
    border-color: transparent;
  }
  .pill.crashed {
    background: var(--danger-bg);
    color: var(--danger);
    border-color: transparent;
  }
  .pill.background {
    color: var(--text);
  }

  @media (prefers-reduced-motion: reduce) {
    * {
      transition: none !important;
      animation: none !important;
    }
  }
</style>
