let tauriBridgePromise = null;

function waitForTauriBridge() {
  if (window.__TAURI__?.tauri) {
    return Promise.resolve(window.__TAURI__);
  }

  if (!tauriBridgePromise) {
    tauriBridgePromise = new Promise((resolve) => {
      let resolved = false;

      const finish = () => {
        if (!resolved && window.__TAURI__?.tauri) {
          resolved = true;
          resolve(window.__TAURI__);
        }
      };

      window.addEventListener("tauri://ready", finish, { once: true });

      const interval = setInterval(() => {
        if (window.__TAURI__?.tauri) {
          clearInterval(interval);
          window.removeEventListener("tauri://ready", finish);
          finish();
        }
      }, 15);

      // Fallback in case the event never fires (e.g., already ready)
      setTimeout(finish, 0);
    });
  }

  return tauriBridgePromise;
}

async function tauriInvoke(command, payload) {
  const bridge = await waitForTauriBridge();
  return bridge.tauri.invoke(command, payload);
}

async function openDialog(options) {
  const bridge = await waitForTauriBridge();
  return bridge.dialog.open(options);
}

const numberFormat = new Intl.NumberFormat("es-ES");

const state = {
  currentPath: "",
  duplicateGroups: [],
  duplicateSelection: new Map(),
  cleanCategories: [],
  cleanPreview: [],
  cleanSelection: new Set(),
  quarantineEntries: [],
  settings: null,
};

const sections = Array.from(document.querySelectorAll(".section"));
const navButtons = Array.from(document.querySelectorAll(".nav__button"));

const dom = {
  toast: document.getElementById("toast"),
  scanPathInput: document.getElementById("scan-path"),
  scanButton: document.getElementById("scan-button"),
  choosePathButton: document.getElementById("choose-path"),
  duplicatesButton: document.getElementById("run-duplicates"),
  duplicatesMinSize: document.getElementById("duplicate-min-size"),
  duplicatesResults: document.getElementById("duplicates-results"),
  duplicateSelectionCount: document.getElementById("duplicate-selection-count"),
  duplicateSelectAll: document.getElementById("duplicate-select-all"),
  duplicateClearSelection: document.getElementById("duplicate-clear-selection"),
  duplicateActionQuarantine: document.getElementById("duplicate-action-quarantine"),
  duplicateActionDelete: document.getElementById("duplicate-action-delete"),
  documentsButton: document.getElementById("run-documents"),
  documentsThreshold: document.getElementById("documents-threshold"),
  documentsThresholdLabel: document.getElementById("documents-threshold-label"),
  documentsResults: document.getElementById("documents-results"),
  imagesButton: document.getElementById("run-images"),
  imagesThreshold: document.getElementById("images-threshold"),
  imagesThresholdLabel: document.getElementById("images-threshold-label"),
  imagesResults: document.getElementById("images-results"),
  cleanCategoriesContainer: document.getElementById("cleaning-categories"),
  cleanMinAge: document.getElementById("cleaning-min-age"),
  cleanLimit: document.getElementById("cleaning-limit"),
  cleanDryRun: document.getElementById("cleaning-dry-run"),
  cleanPreviewButton: document.getElementById("cleaning-preview"),
  cleanRunButton: document.getElementById("cleaning-run"),
  cleanSelectAll: document.getElementById("cleaning-select-all"),
  cleanClearSelection: document.getElementById("cleaning-clear-selection"),
  cleanSelectionCount: document.getElementById("cleaning-selection-count"),
  cleanResults: document.getElementById("cleaning-results"),
  rulesConfigPath: document.getElementById("rules-config-path"),
  rulesBrowseButton: document.getElementById("rules-browse"),
  rulesDryRun: document.getElementById("rules-dry-run"),
  rulesRunButton: document.getElementById("rules-run"),
  rulesResults: document.getElementById("rules-results"),
  quarantineRefresh: document.getElementById("quarantine-refresh"),
  quarantinePurgeDays: document.getElementById("quarantine-purge-days"),
  quarantinePurgeButton: document.getElementById("quarantine-purge"),
  quarantineEntries: document.getElementById("quarantine-entries"),
  settingsForm: document.getElementById("settings-form"),
  settingsDuplicateMinSize: document.getElementById("settings-duplicate-min-size"),
  settingsAutoQuarantine: document.getElementById("settings-auto-quarantine"),
  settingsVerifyRestore: document.getElementById("settings-verify-restore"),
  settingsQuarantineDir: document.getElementById("settings-quarantine-dir"),
  settingsAutoPurgeDays: document.getElementById("settings-auto-purge-days"),
  settingsReset: document.getElementById("settings-reset"),
  statTotalFiles: document.getElementById("stat-total-files"),
  statTotalSize: document.getElementById("stat-total-size"),
  statDuplicateGroups: document.getElementById("stat-duplicate-groups"),
  statDuplicateFiles: document.getElementById("stat-duplicate-files"),
  statDocumentGroups: document.getElementById("stat-document-groups"),
  statImageGroups: document.getElementById("stat-image-groups"),
  statQuarantine: document.getElementById("stat-quarantine"),
  statPotentialSavings: document.getElementById("stat-potential-savings"),
  statLastPath: document.getElementById("stat-last-path"),
  statLastDate: document.getElementById("stat-last-date"),
  statDefaultMinSize: document.getElementById("stat-default-min-size"),
};

function switchSection(sectionId) {
  sections.forEach((section) => section.classList.toggle("active", section.id === sectionId));
  navButtons.forEach((button) => button.classList.toggle("active", button.dataset.section === sectionId));
}

function showToast(message, type = "success") {
  dom.toast.textContent = message;
  dom.toast.classList.remove("hidden", "error", "success");
  dom.toast.classList.add(type === "error" ? "error" : "success");
  setTimeout(() => dom.toast.classList.add("hidden"), 4200);
}

function setButtonLoading(button, loading, label) {
  if (!button) return;
  if (loading) {
    button.dataset.originalLabel = button.textContent;
    button.textContent = label ?? "Procesando…";
    button.disabled = true;
  } else {
    button.textContent = button.dataset.originalLabel ?? button.textContent;
    button.disabled = false;
  }
}

function ensurePath() {
  const value = dom.scanPathInput.value.trim();
  if (value) {
    state.currentPath = value;
    return value;
  }
  if (state.currentPath) {
    return state.currentPath;
  }
  throw new Error("Debes indicar una ruta para escanear.");
}

function toLocaleString(value) {
  return numberFormat.format(value);
}

function updateStats(stats) {
  dom.statTotalFiles.textContent = toLocaleString(stats.total_files);
  dom.statTotalSize.textContent = stats.total_size_human;
  dom.statDuplicateGroups.textContent = toLocaleString(stats.duplicate_groups);
  dom.statDuplicateFiles.textContent = `${toLocaleString(stats.duplicate_files)} archivos duplicados`;
  dom.statDocumentGroups.textContent = toLocaleString(stats.document_groups ?? 0);
  dom.statImageGroups.textContent = toLocaleString(stats.image_groups ?? 0);
  dom.statQuarantine.textContent = toLocaleString(stats.quarantine_entries ?? 0);
  dom.statPotentialSavings.textContent = stats.potential_savings_human;
  dom.statLastPath.textContent = stats.last_scanned_path ?? "Sin escaneo";
  dom.statLastDate.textContent = stats.last_scanned_at ? new Date(stats.last_scanned_at).toLocaleString() : "--";

  if (stats.default_duplicate_min_size_mb !== undefined) {
    const autoText = stats.auto_quarantine_enabled ? "Auto-cuarentena activa" : "Auto-cuarentena desactivada";
    dom.statDefaultMinSize.textContent = `Mínimo duplicados: ${stats.default_duplicate_min_size_mb} MB · ${autoText}`;
  }
}

function renderSimilarityGroups(container, groups, emptyMessage) {
  if (!groups.length) {
    container.classList.add("empty");
    container.innerHTML = `<p>${emptyMessage}</p>`;
    return;
  }

  container.classList.remove("empty");
  container.innerHTML = groups
    .map((group) => {
      const similarity = group.similarity_pct.toFixed(1);
      const meta = `
        <div class="group__header">
          <div class="badge badge--type">${group.category === "documents" ? "Documentos" : "Imágenes"}</div>
          <div class="group__meta">
            <span class="badge badge--score">≈ ${similarity}%</span>
            <span class="badge badge--savings">Ahorro ${group.potential_savings_human}</span>
            <span>${group.total_size_human} totales</span>
          </div>
        </div>
      `;
      const files = group.files
        .map((file) => `
          <div class="file-row">
            <div class="file-row__path">${file.path}</div>
            <div class="file-row__meta">
              <span>${file.size_human}</span>
              ${file.modified_at ? `<span>${new Date(file.modified_at).toLocaleString()}</span>` : ""}
            </div>
          </div>
        `)
        .join("");
      return `<article class="group">${meta}<div class="file-grid">${files}</div></article>`;
    })
    .join("");
}

function buildDuplicateFileRow(groupId, file) {
  const checkboxId = `dup-${groupId}-${btoa(encodeURIComponent(file.path))}`;
  return `
    <div class="file-row">
      <div class="file-row__select">
        <input type="checkbox" class="duplicate-checkbox" id="${checkboxId}" data-group="${groupId}" data-path="${file.path}" />
      </div>
      <label class="file-row__path" for="${checkboxId}">${file.path}</label>
      <div class="file-row__meta">
        <span>${file.size_human}</span>
        ${file.modified_at ? `<span>${new Date(file.modified_at).toLocaleString()}</span>` : ""}
      </div>
      <div class="file-row__actions">
        <button class="btn-icon btn-open-folder" data-path="${file.path}" title="Abrir carpeta">📁</button>
        <button class="btn-icon btn-delete-file" data-path="${file.path}" title="Eliminar archivo">🗑️</button>
      </div>
    </div>
  `;
}

function renderDuplicateGroups() {
  const container = dom.duplicatesResults;
  const groups = state.duplicateGroups;

  if (!groups.length) {
    container.classList.add("empty");
    container.innerHTML = `<p>Ejecuta un análisis para ver grupos de duplicados.</p>`;
    updateDuplicateSelectionSummary();
    return;
  }

  container.classList.remove("empty");
  container.innerHTML = groups
    .map((group) => {
      const header = `
        <div class="group__header">
          <div class="badge badge--type">Duplicados</div>
          <div class="group__meta">
            <span class="badge badge--score">${group.files.length} archivos</span>
            <span class="badge badge--savings">Ahorro ${group.potential_savings_human}</span>
            <span>${group.total_size_human} totales</span>
          </div>
        </div>
      `;

      const files = group.files.map((file) => buildDuplicateFileRow(group.id, file)).join("");
      return `<article class="group" data-group="${group.id}">${header}<div class="file-grid">${files}</div></article>`;
    })
    .join("");

  container.querySelectorAll(".duplicate-checkbox").forEach((checkbox) => {
    const groupId = checkbox.dataset.group;
    const path = checkbox.dataset.path;
    const selected = state.duplicateSelection.get(groupId);
    if (selected && selected.has(path)) {
      checkbox.checked = true;
    }
    checkbox.addEventListener("change", (event) => {
      toggleDuplicateSelection(groupId, path, event.target.checked);
    });
  });

  // Add event listeners for action buttons
  container.querySelectorAll(".btn-open-folder").forEach((button) => {
    button.addEventListener("click", (event) => {
      event.preventDefault();
      openFileLocation(button.dataset.path);
    });
  });

  container.querySelectorAll(".btn-delete-file").forEach((button) => {
    button.addEventListener("click", (event) => {
      event.preventDefault();
      deleteIndividualFile(button.dataset.path);
    });
  });

  updateDuplicateSelectionSummary();
}

function toggleDuplicateSelection(groupId, path, checked) {
  if (!state.duplicateSelection.has(groupId)) {
    state.duplicateSelection.set(groupId, new Set());
  }
  const selection = state.duplicateSelection.get(groupId);
  if (checked) {
    selection.add(path);
  } else {
    selection.delete(path);
    if (selection.size === 0) {
      state.duplicateSelection.delete(groupId);
    }
  }
  updateDuplicateSelectionSummary();
}

function updateDuplicateSelectionSummary() {
  let count = 0;
  state.duplicateSelection.forEach((paths) => (count += paths.size));
  dom.duplicateSelectionCount.textContent = `${count} archivos seleccionados`;
}

function clearDuplicateSelection() {
  state.duplicateSelection.clear();
  dom.duplicatesResults.querySelectorAll(".duplicate-checkbox").forEach((checkbox) => {
    checkbox.checked = false;
  });
  updateDuplicateSelectionSummary();
}

async function loadDuplicateGroups() {
    const groups = await tauriInvoke("list_duplicate_groups");
  state.duplicateGroups = groups;
  state.duplicateSelection.clear();
  renderDuplicateGroups();
}

async function runDuplicateAnalysis() {
  let path;
  try {
    path = ensurePath();
  } catch (error) {
    showToast(error.message, "error");
    return;
  }

  const minSize = Number.parseInt(dom.duplicatesMinSize.value, 10) || 5;
  setButtonLoading(dom.duplicatesButton, true, "Buscando duplicados…");
  try {
    const groups = await tauriInvoke("find_duplicates", {
      request: { path, min_size_mb: minSize },
    });
    state.duplicateGroups = groups;
    state.duplicateSelection.clear();
    renderDuplicateGroups();
    await refreshStats();
    showToast("Duplicados calculados correctamente.");
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudieron calcular los duplicados.", "error");
  } finally {
    setButtonLoading(dom.duplicatesButton, false);
  }
}

async function performDuplicateAction(action) {
  if (state.duplicateSelection.size === 0) {
    showToast("Selecciona al menos un archivo duplicado.", "error");
    return;
  }

  const button = action === "Quarantine" ? dom.duplicateActionQuarantine : dom.duplicateActionDelete;
  setButtonLoading(button, true, action === "Quarantine" ? "Moviendo a cuarentena…" : "Eliminando…");

  try {
    for (const [groupId, paths] of state.duplicateSelection.entries()) {
      if (!paths.size) continue;
      const payload = {
        group_id: groupId,
        action: action.toLowerCase(),
        file_paths: Array.from(paths),
      };
      const response = await tauriInvoke("resolve_duplicate_group", { request: payload });
      if (response.warnings?.length) {
        response.warnings.forEach((warning) => showToast(warning, "error"));
      }
    }
    showToast("Acción aplicada correctamente.");
    await loadDuplicateGroups();
    await refreshStats();
    await loadQuarantineEntries();
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudo aplicar la acción.", "error");
  } finally {
    setButtonLoading(button, false);
  }
}

async function openFileLocation(filePath) {
  if (!filePath) {
    showToast("Ruta de archivo no valida.", "error");
    return;
  }
  try {
    await tauriInvoke("open_file_location", { path: filePath });
  } catch (error) {
    console.error("Error opening file location:", error);
    showToast(error?.message ?? "No se pudo abrir la ubicacion del archivo.", "error");
  }
}

async function deleteIndividualFile(filePath) {
  if (!confirm(`¿Estás seguro de que deseas eliminar este archivo?\n\n${filePath}\n\nEl archivo se moverá a cuarentena.`)) {
    return;
  }

  try {
    await tauriInvoke("delete_file", { path: filePath });
    showToast("Archivo movido a cuarentena.");
    await loadDuplicateGroups();
    await refreshStats();
    await loadQuarantineEntries();
  } catch (error) {
    console.error("Error deleting file:", error);
    showToast(error?.message ?? "No se pudo eliminar el archivo.", "error");
  }
}

async function runDocumentAnalysis() {
  let path;
  try {
    path = ensurePath();
  } catch (error) {
    showToast(error.message, "error");
    return;
  }

  const threshold = Number.parseInt(dom.documentsThreshold.value, 10) / 100;
  dom.documentsThresholdLabel.textContent = dom.documentsThreshold.value;
  setButtonLoading(dom.documentsButton, true, "Analizando documentos…");
  try {
    const response = await tauriInvoke("find_similar_documents", {
      request: { path, threshold },
    });

    // Manejar tanto el formato nuevo (con stats) como el antiguo (array directo)
    const groups = response.groups || response;
    const stats = response.stats;

    // Mostrar estadísticas detalladas si están disponibles
    let statsMessage = "Análisis de documentos completado.";
    if (stats) {
      statsMessage = `Análisis completado: ${stats.files_processed} documentos procesados, ${stats.files_skipped} omitidos, ${stats.groups_found} grupos encontrados (umbral: ${(stats.threshold_used * 100).toFixed(0)}%)`;
    }

    renderSimilarityGroups(dom.documentsResults, groups, "No encontramos documentos similares con ese umbral.");
    await refreshStats();
    showToast(statsMessage);
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudieron analizar los documentos.", "error");
  } finally {
    setButtonLoading(dom.documentsButton, false);
  }
}

async function runImageAnalysis() {
  let path;
  try {
    path = ensurePath();
  } catch (error) {
    showToast(error.message, "error");
    return;
  }

  const threshold = Number.parseInt(dom.imagesThreshold.value, 10) / 100;
  dom.imagesThresholdLabel.textContent = dom.imagesThreshold.value;
  setButtonLoading(dom.imagesButton, true, "Analizando imágenes…");
  try {
    const response = await tauriInvoke("find_similar_images", {
      request: { path, threshold },
    });

    // Manejar tanto el formato nuevo (con stats) como el antiguo (array directo)
    const groups = response.groups || response;
    const stats = response.stats;

    // Mostrar estadísticas detalladas si están disponibles
    let statsMessage = "Análisis de imágenes completado.";
    if (stats) {
      statsMessage = `Análisis completado: ${stats.files_processed} imágenes procesadas, ${stats.files_skipped} omitidas, ${stats.groups_found} grupos encontrados (umbral: ${(stats.threshold_used * 100).toFixed(0)}%)`;
    }

    renderSimilarityGroups(dom.imagesResults, groups, "No hay imágenes similares con el umbral actual.");
    await refreshStats();
    showToast(statsMessage);
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudieron analizar las imágenes.", "error");
  } finally {
    setButtonLoading(dom.imagesButton, false);
  }
}

function renderCleanCategories(categories) {
  if (!categories.length) {
    dom.cleanCategoriesContainer.innerHTML = `<p>No se encontraron categorías de limpieza disponibles.</p>`;
    return;
  }

  dom.cleanCategoriesContainer.innerHTML = categories
    .map((category) => {
      const id = `clean-cat-${category.id.toLowerCase()}`;
      return `
        <label class="cleaning-category" for="${id}">
          <div class="cleaning-category__header">
            <span>${category.name}</span>
            <input type="checkbox" id="${id}" data-category="${category.id}" checked />
          </div>
          <small>${category.description}</small>
          <div class="cleaning-category__meta">
            <span>Seguridad: ${category.safety_level}/10</span>
            <span>Ahorro típico: ${category.typical_savings_mb} MB</span>
          </div>
        </label>
      `;
    })
    .join("");

  dom.cleanCategoriesContainer.querySelectorAll("input[type='checkbox']").forEach((checkbox) => {
    checkbox.addEventListener("change", () => {
      const cat = checkbox.dataset.category;
      if (checkbox.checked) {
        if (!state.cleanCategories.includes(cat)) {
          state.cleanCategories.push(cat);
        }
      } else {
        state.cleanCategories = state.cleanCategories.filter((item) => item !== cat);
      }
    });
  });
}

function renderCleanPreview(items) {
  state.cleanPreview = items;
  state.cleanSelection = new Set(items.map((item) => item.path));

  if (!items.length) {
    dom.cleanResults.classList.add("empty");
    dom.cleanResults.innerHTML = `<p>No se encontraron archivos limpiables con los criterios seleccionados.</p>`;
    updateCleanSelectionSummary();
    return;
  }

  dom.cleanResults.classList.remove("empty");
  dom.cleanResults.innerHTML = items
    .map((item) => {
      const checkboxId = `clean-${btoa(encodeURIComponent(item.path))}`;
      return `
        <div class="cleaning-item" data-path="${item.path}">
          <div class="file-row__select">
            <input type="checkbox" class="cleaning-checkbox" id="${checkboxId}" data-path="${item.path}" checked />
          </div>
          <div>
            <label for="${checkboxId}" class="file-row__path">${item.path}</label>
            <div class="cleaning-item__meta">
              <span>${item.size_human}</span>
              <span>${item.category_name}</span>
              ${item.last_modified ? `<span>Modificado: ${new Date(item.last_modified).toLocaleString()}</span>` : ""}
              ${item.reason ? `<span>${item.reason}</span>` : ""}
            </div>
          </div>
        </div>
      `;
    })
    .join("");

  dom.cleanResults.querySelectorAll(".cleaning-checkbox").forEach((checkbox) => {
    checkbox.addEventListener("change", (event) => {
      const path = event.target.dataset.path;
      if (event.target.checked) {
        state.cleanSelection.add(path);
      } else {
        state.cleanSelection.delete(path);
      }
      updateCleanSelectionSummary();
    });
  });

  updateCleanSelectionSummary();
}

function updateCleanSelectionSummary() {
  dom.cleanSelectionCount.textContent = `${state.cleanSelection.size} archivos seleccionados`;
}

function applySelectionToCheckboxes(container, checked) {
  container.querySelectorAll("input[type='checkbox']").forEach((checkbox) => {
    checkbox.checked = checked;
    checkbox.dispatchEvent(new Event("change"));
  });
}

async function loadCleanCategories() {
  try {
    const categories = await tauriInvoke("list_clean_categories");
    state.cleanCategories = categories.map((cat) => cat.id);
    renderCleanCategories(categories);
  } catch (error) {
    console.error(error);
    dom.cleanCategoriesContainer.innerHTML = `<p>No se pudieron cargar las categorías de limpieza.</p>`;
  }
}

async function previewCleaning() {
  const categories = state.cleanCategories.length ? state.cleanCategories : null;
  const minAge = Number.parseInt(dom.cleanMinAge.value, 10);
  const limit = Number.parseInt(dom.cleanLimit.value, 10);

  setButtonLoading(dom.cleanPreviewButton, true, "Buscando archivos limpiables…");
  try {
    const preview = await tauriInvoke("preview_cleaning", {
      request: {
        categories,
        min_age_days: Number.isFinite(minAge) ? minAge : undefined,
        limit: Number.isFinite(limit) ? limit : undefined,
      },
    });
    renderCleanPreview(preview);
    showToast("Previsualización generada.");
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudo generar la previsualización.", "error");
  } finally {
    setButtonLoading(dom.cleanPreviewButton, false);
  }
}

async function executeCleaning() {
  if (state.cleanSelection.size === 0) {
    showToast("Selecciona al menos un archivo a limpiar.", "error");
    return;
  }

  const categories = state.cleanCategories.length ? state.cleanCategories : null;
  const minAge = Number.parseInt(dom.cleanMinAge.value, 10);
  const dryRun = dom.cleanDryRun.checked;

  // IMPORTANTE: Confirmar ANTES de ejecutar la limpieza
  if (!dryRun) {
    const totalSize = Array.from(state.cleanSelection).reduce((sum, path) => {
      const item = state.cleanPreview.find(p => p.path === path);
      return sum + (item?.size || 0);
    }, 0);
    const sizeFormatted = formatBytes(totalSize);
    const fileCount = state.cleanSelection.size;

    const confirmMessage = `¿Estás seguro de que deseas eliminar ${fileCount} archivo(s) (${sizeFormatted})?\n\nEsta acción NO se puede deshacer. Los archivos se moverán a cuarentena.`;

    if (!confirm(confirmMessage)) {
      return; // Usuario canceló
    }
  }

  setButtonLoading(dom.cleanRunButton, true, dryRun ? "Simulando limpieza…" : "Limpiando…");
  try {
    const response = await tauriInvoke("execute_cleaning", {
      request: {
        categories,
        file_paths: Array.from(state.cleanSelection),
        min_age_days: Number.isFinite(minAge) ? minAge : undefined,
        dry_run,
      },
    });

    const message = dryRun
      ? `Simulación completada. Se limpiarían ${response.stats.files_cleaned} archivos.`
      : `Limpieza completada. Espacio liberado: ${numberFormat.format(response.stats.space_freed)} bytes.`;
    showToast(message);

    await previewCleaning();
    await refreshStats();
    await loadQuarantineEntries();
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudo ejecutar la limpieza.", "error");
  } finally {
    setButtonLoading(dom.cleanRunButton, false);
  }
}

async function browseRulesFile() {
    const selected = await openDialog({ multiple: false, filters: [{ name: "Rules", extensions: ["yaml", "yml", "json"] }] });
  if (typeof selected === "string") {
    dom.rulesConfigPath.value = selected;
  }
}

async function runRules() {
  const configPath = dom.rulesConfigPath.value.trim();
  if (!configPath) {
    showToast("Selecciona un archivo de reglas.", "error");
    return;
  }

  const dryRun = dom.rulesDryRun.checked;
  setButtonLoading(dom.rulesRunButton, true, dryRun ? "Simulando reglas…" : "Aplicando reglas…");
  try {
    const report = await tauriInvoke("apply_rules", {
      request: { config_path: configPath, dry_run },
    });
    renderRulesReport(report);
    await refreshStats();
    showToast(dryRun ? "Simulación de reglas completada." : "Reglas aplicadas correctamente.");
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudieron aplicar las reglas.", "error");
  } finally {
    setButtonLoading(dom.rulesRunButton, false);
  }
}

function renderRulesReport(report) {
  if (!report || !report.results?.length) {
    dom.rulesResults.classList.add("empty");
    dom.rulesResults.innerHTML = `<p>No se encontraron coincidencias con las reglas proporcionadas.</p>`;
    return;
  }

  dom.rulesResults.classList.remove("empty");
  dom.rulesResults.innerHTML = `
    <div>
      <strong>Archivos procesados:</strong> ${toLocaleString(report.total_files_processed)} ·
      <strong>Reglas aplicadas:</strong> ${toLocaleString(report.total_rules_matched)} ·
      <strong>Acciones ejecutadas:</strong> ${toLocaleString(report.total_actions_executed)}
    </div>
    <table class="rules-table">
      <thead>
        <tr>
          <th>Archivo</th>
          <th>Regla</th>
          <th>Acciones</th>
          <th>Resultado</th>
        </tr>
      </thead>
      <tbody>
        ${report.results
          .map((result) => `
            <tr>
              <td>${result.file_path}</td>
              <td>${result.rule_name}</td>
              <td>${result.actions.join(", ") || "--"}</td>
              <td>${result.success ? "✅" : `❌ ${result.error ?? "Error"}`}</td>
            </tr>
          `)
          .join("")}
      </tbody>
    </table>
  `;
}

async function loadQuarantineEntries() {
  try {
    const entries = await tauriInvoke("list_quarantine_entries");
    state.quarantineEntries = entries;
    renderQuarantineEntries(entries);
  } catch (error) {
    console.error(error);
    dom.quarantineEntries.classList.add("empty");
    dom.quarantineEntries.innerHTML = `<p>No se pudieron cargar las entradas de cuarentena.</p>`;
  }
}

function renderQuarantineEntries(entries) {
  if (!entries.length) {
    dom.quarantineEntries.classList.add("empty");
    dom.quarantineEntries.innerHTML = `<p>No hay archivos en cuarentena.</p>`;
    return;
  }

  dom.quarantineEntries.classList.remove("empty");
  dom.quarantineEntries.innerHTML = entries
    .map((entry) => `
      <article class="quarantine-entry" data-id="${entry.id}">
        <div class="quarantine-entry__header">
          <span>${entry.original_path}</span>
          <small>Quarantena desde ${new Date(entry.quarantined_at).toLocaleString()}</small>
        </div>
        <div class="quarantine-entry__meta">
          <span>${entry.size_human}</span>
          <span>Motivo: ${entry.reason}</span>
        </div>
        <div class="quarantine-entry__actions">
          <button class="button primary quarantine-restore" data-id="${entry.id}">Restaurar</button>
        </div>
      </article>
    `)
    .join("");
}

async function restoreQuarantineEntry(id) {
  try {
    await tauriInvoke("restore_quarantine_entry", { request: { id, verify: undefined } });
    showToast("Archivo restaurado correctamente.");
    await loadQuarantineEntries();
    await refreshStats();
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudo restaurar el archivo.", "error");
  }
}

async function purgeQuarantine() {
  const days = Number.parseInt(dom.quarantinePurgeDays.value, 10);

  // IMPORTANTE: Confirmar ANTES de purgar la cuarentena
  const confirmMessage = Number.isFinite(days)
    ? `¿Estás seguro de que deseas eliminar PERMANENTEMENTE todos los archivos en cuarentena con más de ${days} días?\n\nEsta acción NO se puede deshacer.`
    : `¿Estás seguro de que deseas eliminar PERMANENTEMENTE TODOS los archivos en cuarentena?\n\nEsta acción NO se puede deshacer.`;

  if (!confirm(confirmMessage)) {
    return; // Usuario canceló
  }

  setButtonLoading(dom.quarantinePurgeButton, true, "Purgando…");
  try {
    const response = await tauriInvoke("purge_quarantine", {
      request: {
        older_than_days: Number.isFinite(days) ? days : undefined,
      },
    });
    showToast(`Purgados ${response.purged} elementos.`);
    await loadQuarantineEntries();
    await refreshStats();
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudo purgar la cuarentena.", "error");
  } finally {
    setButtonLoading(dom.quarantinePurgeButton, false);
  }
}

async function loadSettings() {
  try {
    const settings = await tauriInvoke("get_settings");
    state.settings = settings;
    dom.settingsDuplicateMinSize.value = settings.duplicate_min_size_mb ?? 10;
    dom.settingsAutoQuarantine.checked = settings.auto_quarantine ?? false;
    dom.settingsVerifyRestore.checked = settings.verify_before_restore ?? true;
    dom.settingsQuarantineDir.value = settings.quarantine_dir ?? "";
    dom.settingsAutoPurgeDays.value = settings.auto_purge_days ?? 30;
  } catch (error) {
    console.error(error);
    showToast("No se pudieron cargar las preferencias.", "error");
  }
}

async function submitSettings(event) {
  event.preventDefault();
  setButtonLoading(dom.settingsForm.querySelector("button[type='submit']"), true, "Guardando…");
  try {
    const payload = {
      duplicate_min_size_mb: Number.parseInt(dom.settingsDuplicateMinSize.value, 10),
      auto_quarantine: dom.settingsAutoQuarantine.checked,
      verify_before_restore: dom.settingsVerifyRestore.checked,
      quarantine_dir: dom.settingsQuarantineDir.value.trim() || undefined,
      auto_purge_days: Number.parseInt(dom.settingsAutoPurgeDays.value, 10),
    };
    const updated = await tauriInvoke("update_settings", { request: payload });
    state.settings = updated;
    showToast("Preferencias actualizadas correctamente.");
    await refreshStats();
  } catch (error) {
    console.error(error);
    showToast(error?.message ?? "No se pudieron guardar las preferencias.", "error");
  } finally {
    setButtonLoading(dom.settingsForm.querySelector("button[type='submit']"), false);
  }
}

async function refreshStats() {
  try {
    const stats = await tauriInvoke("get_stats");
    updateStats(stats);
  } catch (error) {
    console.error(error);
  }
}

async function runInitialLoad() {
  await Promise.all([
    refreshStats(),
    loadDuplicateGroups(),
    loadCleanCategories(),
    loadQuarantineEntries(),
    loadSettings(),
  ]);
}

function attachEventListeners() {
  navButtons.forEach((button) => {
    button.addEventListener("click", () => switchSection(button.dataset.section));
  });

  dom.choosePathButton.addEventListener("click", async () => {
    const selected = await openDialog({ directory: true, multiple: false });
    if (typeof selected === "string") {
      dom.scanPathInput.value = selected;
      state.currentPath = selected;
    }
  });

  dom.scanButton.addEventListener("click", async () => {
    try {
      const path = ensurePath();
      const response = await tauriInvoke("scan_directory", { request: { path, incremental: false } });
      state.currentPath = response.scanned_path;
      showToast("Escaneo completado correctamente.");
      await Promise.all([refreshStats(), loadDuplicateGroups(), loadQuarantineEntries()]);
    } catch (error) {
      console.error(error);
      showToast(error?.message ?? "No se pudo completar el escaneo.", "error");
    }
  });

  dom.duplicatesButton.addEventListener("click", runDuplicateAnalysis);
  dom.duplicateSelectAll.addEventListener("click", () => {
    state.duplicateGroups.forEach((group) => {
      state.duplicateSelection.set(group.id, new Set(group.files.map((file) => file.path)));
    });
    dom.duplicatesResults.querySelectorAll(".duplicate-checkbox").forEach((checkbox) => {
      checkbox.checked = true;
    });
    updateDuplicateSelectionSummary();
  });
  dom.duplicateClearSelection.addEventListener("click", clearDuplicateSelection);
  dom.duplicateActionQuarantine.addEventListener("click", () => performDuplicateAction("Quarantine"));
  dom.duplicateActionDelete.addEventListener("click", () => performDuplicateAction("Delete"));

  dom.documentsButton.addEventListener("click", runDocumentAnalysis);
  dom.imagesButton.addEventListener("click", runImageAnalysis);

  dom.cleanPreviewButton.addEventListener("click", previewCleaning);
  dom.cleanRunButton.addEventListener("click", executeCleaning);
  dom.cleanSelectAll.addEventListener("click", () => {
    state.cleanSelection = new Set(state.cleanPreview.map((item) => item.path));
    dom.cleanResults.querySelectorAll(".cleaning-checkbox").forEach((checkbox) => {
      checkbox.checked = true;
    });
    updateCleanSelectionSummary();
  });
  dom.cleanClearSelection.addEventListener("click", () => {
    state.cleanSelection.clear();
    dom.cleanResults.querySelectorAll(".cleaning-checkbox").forEach((checkbox) => {
      checkbox.checked = false;
    });
    updateCleanSelectionSummary();
  });

  dom.rulesBrowseButton.addEventListener("click", browseRulesFile);
  dom.rulesRunButton.addEventListener("click", runRules);

  dom.quarantineRefresh.addEventListener("click", loadQuarantineEntries);
  dom.quarantinePurgeButton.addEventListener("click", purgeQuarantine);
  dom.quarantineEntries.addEventListener("click", (event) => {
    if (event.target.classList.contains("quarantine-restore")) {
      const id = event.target.dataset.id;
      restoreQuarantineEntry(id);
    }
  });

  dom.settingsForm.addEventListener("submit", submitSettings);
  dom.settingsReset.addEventListener("click", loadSettings);
}

(async function init() {
  attachEventListeners();
  await runInitialLoad();
})();

