//! # de1-domain
//!
//! The Crema espresso **domain model** — the layer above the wire protocol.
//!
//! Sans-IO, like the rest of the core:
//!
//! - [`profile`] — the [`Profile`] recipe model and its assembly into the
//!   `de1-protocol` upload packets.
//! - [`profile_import`] — importers for the legacy DE1-app profile formats
//!   (v2 JSON and the original Tcl-dictionary `.tcl` files), plus a v2 JSON
//!   exporter.
//! - [`builtin`] — the standard DE1 profiles, vendored and shipped as built-in
//!   Crema [`Profile`]s ("batteries included").
//! - [`shot`] — the [`ShotMonitor`] state machine, which observes a shot and
//!   records it.
//! - [`water`] — the [`WaterMonitor`] state machine, the sibling of
//!   [`ShotMonitor`] for hot-water and flush sessions.
//! - [`steam`] — the [`SteamMonitor`] state machine, the sibling for steam
//!   sessions, eco mode, and steam-clog detection.
//! - [`history`] — [`StoredShot`], a completed shot persisted to history.
//! - [`history_import`] / [`history_export`] — legacy `.shot` and modern v2
//!   `.shot.json` importers, plus the symmetric v2 exporter so a shell can
//!   share / upload a Crema shot in the community contract.
//! - [`decent_shot_record`](mod@decent_shot_record) / [`decent_wire`] — the decentespresso.com
//!   shot upload: a [`StoredShot`] as a decaid `ShotRecord`, and the
//!   classification of the support API's HTTP replies, shared by both shells.
//! - [`stop`] — [`AutoStop`], the stop-at-weight / stop-at-volume controller.
//! - [`flow`] — [`FlowEstimator`], robust weight/mass-flow estimation for SAW.
//! - [`filter`] — [`median`](filter::median) computation, for smoothing a
//!   vibration-noisy signal.
//! - [`session`] — [`SessionTimer`], the timing core shared by the monitors,
//!   and [`Session`](session::Session), what's known about the running flow.
//! - [`bean`] — pure roast-classification helpers ([`roast_band`],
//!   [`days_off_roast`], [`roast_freshness`]) plus the bean library
//!   types ([`Bean`], [`Roaster`], [`ShotBean`], [`BeanOrigin`],
//!   [`BeanMix`]) that every shell consumes via `#[typeshare]`.
//! - [`visualizer_sync`] — pure Visualizer-sync helpers: djb2-based
//!   de-dup signatures ([`signature_for_shot`], [`signature_for_bean`],
//!   [`signature_for_roaster`]) and the [`reconcile_shots`] action
//!   planner, ported from the web shell's `shot-sync-signatures.ts`
//!   so every shell shares one algorithm.
//! - [`bean_sync`] — the pure halves of the Visualizer bean / roaster sync
//!   (write envelopes, catalogue-link resolution, push planning) and the
//!   roaster duplicate detection + merge plan, shared by every shell.
//! - [`visualizer_catalogue`] — the Visualizer canonical-catalogue search
//!   response parsers, the pick → bean / roaster autofill rules
//!   ([`catalogue_pick`], [`catalogue_roaster_autofill`]) and the clash lists
//!   ([`catalogue_clashes`]) behind the bean and roaster forms' catalogue
//!   search.
//! - [`ids`] — [`new_profile_id`], the one canonical profile-ID minter
//!   (UUID v7, RFC 9562). Built-in IDs are pre-generated into
//!   `profiles/builtin.json` by the `gen-builtin-ids` binary in this
//!   crate; custom profiles call this from the shell via the wasm /
//!   UniFFI bridges.

pub mod accessory_links;
pub mod app_settings;
pub mod archive_plan;
pub mod auto_tare;
pub mod backup_due;
pub mod backup_plan;
pub mod backup_retention;
pub mod bag_grind;
pub mod bag_grind_settings;
pub mod bag_prompt;
pub mod bean;
pub mod bean_coerce;
pub mod bean_filter;
pub mod bean_import;
pub mod bean_picker;
pub mod bean_search;
pub mod bean_sync;
pub mod beanconqueror;
pub mod blank_bean;
pub mod bounds;
pub mod brand;
pub mod brew;
pub mod brew_builtin;
pub mod brew_custom;
pub mod brew_dose;
pub mod brew_layers;
pub mod brew_selection;
pub mod builtin;
pub mod calibration_copy;
pub mod capture_retention;
pub mod chart_transform;
/// Lenient number-or-string deserialization shared by the JSON importers.
mod coerce;
pub mod cold_maintenance;
pub mod confirm;
pub mod connect_sweep;
pub mod container;
pub mod crema_jsonl;
pub mod crema_profile;
pub mod cup_end;
pub mod cup_lines;
pub mod decent_applog;
pub mod decent_shot_record;
pub mod decent_wire;
pub mod deleted_shots;
pub mod descale_boiler;
pub mod dial_in;
pub mod dose_steady;
pub mod duration;
pub mod effective_profile;
pub mod error;
pub mod filter;
pub mod firmware_builds;
pub mod firmware_image;
pub mod first_step_guard;
pub mod flow;
pub mod flow_cal_control;
pub mod flow_calibration;
pub mod flow_weight;
pub mod grind_value;
pub mod grinder;
pub mod grinder_catalogue;
pub mod grinder_settings;
pub mod history;
pub mod history_export;
pub mod history_import;
pub mod hot_water;
pub mod idle_sleep;
pub mod ids;
pub mod library_edit;
pub mod library_view;
pub mod load_verdict;
pub mod maintenance;
pub mod milk_lead;
pub mod milk_stop;
mod mirror_run;
pub mod mode_tap;
pub mod mode_targets;
pub mod oauth_callback;
pub mod pour_averages;
pub mod profile;
pub mod profile_bounds;
pub mod profile_file;
pub mod profile_fingerprint;
pub mod profile_import;
pub mod profile_roast;
pub mod profile_time;
pub mod profile_view;
pub mod pull_run;
pub mod quick_save;
pub mod recipe;
pub mod recipe_call;
pub mod recipe_edit;
pub mod recipe_grinder;
pub mod recipe_icon;
pub mod recipe_import;
pub mod recipe_legacy;
pub mod recipe_lists;
pub mod recipe_outside;
pub mod recipe_pick;
pub mod recipe_quick_save;
pub mod recipe_relay;
pub mod recipe_save;
pub mod recipe_share;

pub mod recipe_rules;
pub mod recipe_run;
pub mod recipe_shot_cup;
pub mod recipe_status;
pub mod recipe_store;
pub mod recipe_templates;
pub mod recipe_update;
pub mod recipe_validate;
pub mod recipe_view;
pub mod replay;
pub mod retention_fit;
pub mod run_detail;
pub mod run_history;
pub mod run_record;
pub mod run_row;
pub mod saver;
pub mod saver_feeds;
pub mod saver_presence;
pub mod saver_weather;
pub mod saw_learning;
pub mod scale_buttons;
pub mod scale_trust;
pub mod screen_hold;
pub mod session;
pub mod setting_copy;
pub mod settings_import;
pub mod settings_import_plan;
pub mod settings_registry;
pub mod shot;
pub mod shot_behind;
pub mod shot_capture;
pub mod shot_dose;
pub mod shot_effects;
pub mod shot_extraction;
pub mod shot_grinder;
pub mod shot_merge;
pub mod shot_quality;
pub mod shot_summary;
pub mod start_policy;
pub mod steam;
pub mod steam_calc;
pub mod steam_input;
pub mod step_endings;
pub mod step_weight;
pub mod stolen_serials;
pub mod stop;
pub mod sync_failure;
pub mod sync_run;
pub mod tank;
pub mod units;
pub mod visualizer_catalogue;
pub mod visualizer_error;
pub mod visualizer_gate;
pub mod visualizer_sync;
pub mod visualizer_wire;
pub mod volume;
pub mod wake_schedule;
pub mod warmup;
pub mod water;
pub mod water_follow;
pub mod water_pour;
pub mod webhook;
pub mod weight_chip;
pub mod weight_gate;
pub mod widget;
pub mod yield_target;

pub use archive_plan::{
    ARCHIVE_IMAGES_DIR, ArchiveEntry, ArchiveFormat, ArchiveFormatInfo, ArchiveImport,
    ArchiveLayout, ArchivePhoto, ArchivePhotoBinds, ArchiveRead, ArchiveReadPlan, ArchiveRefusal,
    ArchiveRefusalCode, ArchiveZip, BC_MAIN_MEMBER, BcArchivePlan, ImportedShotPlan,
    LIBRARY_JSONL_MEMBER, LibraryArchivePlan, archive_export_formats, archive_export_formats_json,
    archive_layout, archive_layout_json, archive_photo_binds, archive_photo_binds_json,
    archive_read_plan, archive_read_plan_json, archive_zip_read_plan, bc_archive_import,
    bc_archive_import_json, bc_archive_plan, bc_archive_plan_json, imported_shot_plan,
    imported_shot_plan_json, library_archive_import, library_archive_import_json,
    library_archive_plan, library_archive_plan_json,
};
pub use auto_tare::{
    AUTO_TARE_HOLDOFF_MS, AUTO_TARE_SETTLE_BAND_G, AUTO_TARE_SETTLE_SAMPLES,
    MAX_PRE_SHOT_ZERO_OFFSET_G, TareSettleWindow, pre_shot_zero_offset,
};
pub use backup_due::{
    AUTO_BACKUP_INTERVAL_MS, AutoBackupDueInput, BACKUP_REMINDER_DAYS, BackupReminderInput,
    ShotSpan, auto_backup_due, auto_backup_due_json, backup_reminder_due, backup_reminder_due_json,
};
pub use backup_plan::{
    BackupImport, BackupLine, BackupManifest, BackupRecord, BackupScan, LineError, LocalState,
    MAX_BACKUP_LINE_BYTES, ParsedBackupLine, RestoreMode, RestoreOpts, RestorePlan,
    backup_run_line, common_is_pristine, common_is_pristine_json, import_backup_bytes,
    import_backup_bytes_json, parse_backup_line, parse_backup_line_json, parse_backup_line_parsed,
    plan_restore, plan_restore_json, scan_backup_bytes, scan_backup_bytes_json,
};
pub use backup_retention::{
    AutoBackupName, AutoBackupRetention, BackupCounts, BackupFile, BackupFileInfo, BackupShrink,
    BackupShrinkKind, auto_backup_file_name, auto_backup_retention, auto_backup_retention_json,
    describe_backup_file, describe_backup_file_json, newest_auto_backup, newest_auto_backup_json,
    parse_auto_backup_name,
};
pub use bag_grind::{
    AutoSaveInput, BagGrind, BagGrindSlot, BagSelectInput, BagSelection, GrindSave,
    GrinderPickInput, GrinderPickRow, GrinderSwitchInput, LastGrind, LastGrindRow, NO_GRINDER_ID,
    SelectionChange, SelectionState, SetTo, StagedGrinderPick, StagedGrindersInput,
    StagedGrindersSave, auto_save_shot_grind, auto_save_shot_grind_json, bag_editor_grinders,
    bag_editor_grinders_json, bag_grind_slot, bag_grind_slots, bag_grind_slots_json,
    bag_grinds_to_fix, bag_grinds_to_fix_json, bag_selection_undo, bag_selection_undo_json,
    grind_family, grinder_pick_rows, grinder_pick_rows_json, last_grinds_from_rows,
    last_grinds_from_rows_json, migrate_bag_grinds, new_bag_grind_row, new_bag_grind_row_json,
    newest_shot_grind, newest_shot_grind_json, pick_grind, resolve_bag_selection,
    resolve_bag_selection_json, resolve_grinder_switch, resolve_grinder_switch_json,
    save_bag_grind, save_bag_grind_json, save_bag_grind_with_settings,
    save_bag_grind_with_settings_json, stage_grinder_pick, stage_grinder_pick_json,
    staged_grinders_on_save, staged_grinders_on_save_json,
};
pub use bag_grind_settings::{
    BagGrindSettingsEdit, BagGrindSettingsEdited, BagGrindSettingsView, ExportedPreset,
    PresetChoice, bag_grind_settings_view, bag_grind_settings_view_json, edit_bag_grind_settings,
    edit_bag_grind_settings_json,
};
pub use bag_prompt::{BagPromptInput, PROMPT_ARM_MS, bag_prompt_shows, bag_prompt_shows_json};
pub use bean::{
    BREWS_REMAINING_WINDOW, BagStock, Bean, BeanMix, BeanOrigin, BeanRoastType,
    DEFAULT_DOSE_PER_BREW_G, DuplicateRoasterInput, LOW_STOCK_BREWS, RoastBand, RoastFreshness,
    Roaster, ShotBean, bag_stock, bag_stock_json, bean_tombstone, bean_tombstone_json,
    brews_remaining_estimate, credit_shot_debit, days_off_roast, debit_remaining, debit_taken,
    duplicate_bean, duplicate_bean_json, duplicate_roaster, duplicate_roaster_json,
    resettle_remaining, resettled_bag_debit, roast_band, roast_band5, roast_freshness,
    roaster_tombstone, roaster_tombstone_json, set_bean_frozen, set_bean_frozen_json,
    shot_bean_snapshot_json,
};
pub use bean_coerce::{
    coerce_bean, coerce_bean_json, coerce_grinder, coerce_grinder_json, coerce_roaster,
    coerce_roaster_json,
};
pub use bean_filter::{
    BeanFilterQuery, BeanFilterResult, BeanRoastCounts, BeanStatusCounts, BeanStatusFilter,
    BeanTagCount, filter_beans, filter_beans_json,
};
pub use bean_import::{BeanImportMerge, merge_bean_import, merge_bean_import_json};
pub use bean_picker::{
    BeanPickerQuery, BeanPickerResult, bean_picker, bean_picker_json, rank_beans_for_picker,
};
pub use bean_search::{
    FieldHit, SearchField, SearchHit, SearchSegment, search_beans, search_beans_json,
    search_roasters, search_roasters_json,
};
pub use bean_sync::{
    BeanPushItem, BeanSyncScope, RoasterDeletePlan, RoasterDuplicate, RoasterLinkPatch,
    RoasterMergePlan, RoasterPushItem, bag_roaster_remote_id, bag_roaster_remote_id_json,
    bean_sync_scope, bean_sync_scope_json, coffee_bag_write_request, coffee_bag_write_request_json,
    detect_roaster_duplicates, detect_roaster_duplicates_json, merge_pulled_bag,
    merge_pulled_roaster, merge_pulled_roaster_json, plan_bean_push, plan_bean_push_json,
    plan_roaster_delete, plan_roaster_delete_json, plan_roaster_link_patches,
    plan_roaster_link_patches_json, plan_roaster_merge, plan_roaster_merge_json, plan_roaster_push,
    plan_roaster_push_json, remote_ids_needing_detail, remote_ids_needing_detail_json,
    remote_roaster_unlinked, remote_roaster_unlinked_json, resolve_roaster_catalogue_link,
    resolve_roaster_catalogue_link_json, roaster_write_request, roaster_write_request_json,
    sync_direction_pulls, sync_direction_pushes,
};
pub use beanconqueror::{
    ImportDiagnostics, ImportPlan, ImportedShot, crema_to_bc_main_json,
    crema_to_bc_main_json_from_envelope, import_beanconqueror_json,
};
pub use blank_bean::{BLANK_BAG_SIZE_G, BlankBeanInput, blank_bean, blank_bean_json};
pub use bounds::{
    BrewDefaultsBounds, ProfileEditorBounds, QuickControlBounds, RecipeEditorBounds,
    STEAM_TEMP_MIN_C, brew_defaults_bounds, brew_defaults_bounds_json, clamp_steam_temp,
    profile_editor_bounds, profile_editor_bounds_json, quick_control_bounds,
    quick_control_bounds_for, quick_control_bounds_for_grinder_json, quick_control_bounds_json,
    recipe_editor_bounds, recipe_editor_bounds_json,
};
pub use brew::{
    BREW_METHOD_OTHER, BrewHistoryStats, BrewLogGrind, BrewLogGrindInput, BrewLogPrefill,
    BrewLogSeedInput, BrewLogSeeds, BrewMethodPreset, BrewRecipe, BrewSample, BrewSeedInput,
    BrewSeries, BrewStatInput, BrewStep, BrewStepKind, DEFAULT_LOG_METHOD, RecipeTimeEstimate,
    StageMark, StairSegment, StepAdvance, blank_recipe, blank_recipe_json, brew_history_stats,
    brew_log_grind, brew_log_grind_json, brew_log_seeds, brew_log_seeds_json, brew_method_preset,
    brew_method_presets, brew_method_presets_json, is_espresso_method, max_planned_target,
    max_planned_target_json, normalize_brew_method, planned_staircase, planned_staircase_json,
    ratio_for_method, recipe_estimated_duration_json, recipe_planned_pour_total_g_json,
};
pub use brew_builtin::{
    BUILTIN_BREW_RECIPE_COUNT, BUILTIN_RECIPE_ID_PREFIX, RecipeLibrary, RecipeLibraryMigration,
    builtin_brew_recipe, builtin_brew_recipes, builtin_brew_recipes_json, builtin_recipe_docs,
    builtin_recipes_json, default_builtin_recipe_id, duplicate_recipe, duplicate_recipe_json,
    is_builtin_recipe, is_legacy_default_recipe, migrate_recipe_library,
    migrate_recipe_library_json,
};
pub use brew_custom::{
    BrewMethodStyle, CUSTOM_METHOD_ID_PREFIX, CUSTOM_METHOD_LABEL_MAX_CHARS, CustomBrewMethod,
    CustomMethodLabelCheck, CustomMethodLabelError, CustomMethodLabelInput, blank_recipe_for_style,
    blank_recipe_for_style_json, brew_method_presets_with_custom,
    brew_method_presets_with_custom_json, brew_method_style_seeds, brew_method_style_seeds_json,
    custom_method_preset, is_custom_method_id, resolve_brew_method_preset,
    validate_custom_method_label, validate_custom_method_label_json,
};
pub use brew_dose::{
    BREW_DOSE_LOCKED, BREW_DOSE_MAX_G, BREW_DOSE_MIN_G, BREW_DOSE_OTHER_RECIPE, BREW_DOSE_STEP_G,
    BrewDose, BrewDoseView, BrewWaterAction, brew_dose_edits, brew_dose_label, brew_dose_view,
    recipe_brew_step, typed_brew_dose,
};
pub use brew_layers::{
    CupInputs, DoseReading, HubCup, Level, RecipeShotPreview, ResolvedCup, SourceNote, Sourced,
    cup_dose, resolve_cup, resolve_cup_json,
};
pub use brew_selection::{
    BrewMode, BrewPickInput, BrewPickLock, BrewPickLockInput, BrewPickLockReason, BrewSelection,
    BrewSelectionInput, BrewSelectionKind, BrewSelectionView, HubProfileInput, LOCK_NOTE_BREW,
    LOCK_NOTE_SHOT, MAX_SELECTION_ID_CHARS, RecipeSummary, StoredBrewSelection, brew_mode,
    brew_pick_lock, brew_pick_lock_json, brew_selection, brew_selection_view,
    brew_selection_view_json, follow_hub_profile, follow_hub_profile_json, pick_brew_selection,
    pick_brew_selection_json, recipe_summary, recipe_summary_json,
};
pub use builtin::{BUILTIN_PROFILE_COUNT, builtin_profiles};
pub use calibration_copy::{
    CALIBRATION_SHOW_FACTORY_RESET, CalibrationRefusal, CalibrationRefusalInput,
    CalibrationRowInput, CalibrationRowText, calibration_confirm_word, calibration_refusal_message,
    calibration_refusal_message_json, calibration_row_text_json,
};
pub use capture_retention::{
    CaptureKeep, CaptureSession, CapturedShot, captures_to_drop, captures_to_drop_json,
    sessions_to_drop, sessions_to_drop_json,
};
pub use chart_transform::{
    PRESSURE_SMOOTH_WINDOW, SmoothPressureInput, smooth_pressure, smooth_pressure_json,
};
pub use cold_maintenance::{
    COLD_MAINTENANCE_MIN_FIRMWARE_BUILD, DESCALE_SCHEDULE, DESCALE_TOTAL_SECONDS, DescaleEnding,
    DescaleProgress, DescaleTracker, MaintenanceFailure, MaintenancePhase,
    cold_maintenance_profile, firmware_drops_cold_requests, is_machine_heating,
    is_maintenance_state, is_run_now_state, maintenance_request_allowed,
    maintenance_request_allowed_by_name, needs_cold_workaround,
};
pub use confirm::{
    BackupDestination, ConfirmAction, ConfirmGate, ConfirmLevel, ConfirmQuestion, ConfirmText,
    DiscardChangesText, ERASE_ALL_TYPED_WORD, FIRMWARE_UPDATE_TYPED_WORD, ForgetDeviceInput,
    ForgetDeviceText, ForgetKind, MaintenanceCycle, REPLACE_TYPED_WORD, back_up_first_label,
    back_up_first_label_json, confirm_gate, confirm_gate_json, confirm_text, confirm_text_json,
    discard_changes_text, discard_changes_text_json, forget_device_text, forget_device_text_json,
};
pub use connect_sweep::{
    ConnectSweepSettings, USB_CHARGER_CHECK_INTERVAL_MS, UsbChargingMode, usb_charger_decision,
};
pub use container::{
    Container, ContainerDraft, ContainerEdit, ContainerMatch, ContainerShape, Contents, DeviceRole,
    Target, TargetMode, UsualScale, add_container, add_container_json, close_containers,
    close_containers_json, coerce_container, coerce_container_json, container_tolerance_g,
    delete_container, delete_container_json, edit_container, edit_container_json, match_container,
    match_container_json,
};
pub use crema_jsonl::{
    BackupExport, BackupHeader, BackupImportPlan, BackupPrelude, BackupShotLine, CremaExportHeader,
    OmittedBackupRow, backup_prelude_jsonl, backup_shot_line, backup_tail_jsonl,
    export_backup_jsonl_from_json, export_jsonl, export_jsonl_from_json,
    import_backup_jsonl_to_plan_json, import_jsonl_to_plan_json, parse_backup_jsonl, parse_jsonl,
};
pub use crema_profile::{
    BrewDefaults, CremaProfile, ProfileSegment, ProfileSource, Roast, blank_crema_profile_json,
    blank_profile, builtin_crema_profiles_json, crema_profile_from_wire_json,
    crema_profile_to_wire_json, default_brew_defaults_json, default_segments,
    default_segments_json, from_wire, to_wire, with_ratio_yield_json,
};
pub use cup_end::{
    BrewReading, BrewTyped, CUP_UNDO_WINDOW, CupEndInput, CupEndOutput, CupEndReason, CupEnded,
    CupEvent, CupField, CupState, CupUndoRefusal, EndedCup, RecipeShotCup, RecipeShotSet,
    cup_end_json,
};
pub use cup_lines::{
    CUP_GRIND_RESET_NOTE, CUP_LINE_MAX_VALUES, CupBrewInput, CupBrewItem, CupClearedInput,
    CupClearedLine, CupGrindInput, CupItem, CupLine, CupLineAction, CupLineKind, CupMilkItem,
    CupView, CupViewInput, CupViewRequest, cup_cleared_line, cup_cleared_line_json, cup_values,
    cup_values_text, cup_view, cup_view_json,
};
pub use decent_applog::{
    APPLOG_UPLOAD_PATH, DecentAppLogBody, DecentAppLogInput, DecentAppLogReply, decent_applog_body,
    decent_applog_body_json, decent_applog_reply, decent_applog_reply_json,
};
pub use decent_shot_record::{
    BREW_LOG_NOT_UPLOADABLE, decent_shot_record, decent_shot_record_json, firmware_build_number,
};
pub use decent_wire::{
    DecentLoginReply, DecentMachine, DecentMachinesReply, DecentUploadReply, decent_known_serial,
    decent_login_token, decent_login_token_json, decent_machines, decent_machines_json,
    decent_shot_view_url, decent_upload_reply, decent_upload_reply_json, extract_decent_id,
    parse_decent_machines,
};
pub use deleted_shots::{
    DELETED_SHOTS_CAP, DeletedShot, DeletingShot, RecordDeletedInput, record_deleted_shots,
    record_deleted_shots_json,
};
pub use descale_boiler::{DESCALE_MAX_STEAM_C, DescaleBoiler, DescaleBoilerTracker};
pub use dial_in::{
    DialInContext, DialInPlan, DialInProfile, DialInShot, DialInTarget, dial_in_from_shot,
    dial_in_from_shot_json,
};
pub use dose_steady::{
    AT_ZERO_G, BREW_WEIGH_BAND, CupDoseOffer, CupOfferContext, DOSE_STEADY_BAND_G,
    DOSE_STEADY_MIN_READINGS, DOSE_STEADY_MS, DoseWeigh, SteadyDetector, cup_dose_offer_json,
    dose_weigh,
};
pub use effective_profile::{
    BrewTempRange, CupChanges, PREINFUSION_DIAL_MAX_S, PreinfusionDial, STEP_FLOOR_C,
    brew_temp_anchor, brew_temp_range, brew_temp_range_json, cup_yield_max_g,
    effective_crema_profile, effective_crema_profile_json, effective_profile_fingerprint,
    effective_profile_fingerprint_json, normalize_cup_changes, normalize_cup_changes_json,
    parse_cup_changes, preinfusion_dial, preinfusion_dial_json, preinfusion_seconds,
    preinfusion_seconds_json, resolved_yield_g, set_ratio_override, set_yield_override,
    with_derived_brew_temp, with_derived_brew_temp_json,
};
pub use error::{DomainError, ImportError};
#[cfg(any(test, feature = "test-tables"))]
pub use firmware_builds::test_tables as firmware_build_test_tables;
pub use firmware_builds::{
    FirmwareBuildReport, FirmwareBuildStatus, FirmwareChannel, FirmwareLabel,
    KNOWN_FIRMWARE_BUILDS, KNOWN_FIRMWARE_BUILDS_REVISION, KNOWN_FIRMWARE_BUILDS_VERIFIED,
    classify_firmware_build, classify_firmware_build_json, stable_firmware_build,
};
pub use firmware_image::{
    BENGLE_BOARD_MARKER, DE1_BOARD_MARKER, FIRMWARE_CHUNK_LEN, FIRMWARE_HEADER_LEN,
    FIRMWARE_MANIFEST_REVISION, FIRMWARE_MANIFEST_VERIFIED, FirmwareArtifact, FirmwareHeader,
    FirmwareImageCheck, FirmwareImageError, firmware_artifact_for_channel, firmware_manifest,
    offered_firmware, offered_firmware_json, parse_firmware_header, preselected_firmware,
    sha256_hex, validate_firmware_image, validate_firmware_image_json,
};
pub use first_step_guard::{FIRST_STEP_FIX_BUILD, runs_first_step, with_first_step_guard};
pub use flow::{Estimate, FlowAlgorithm, FlowEstimator};
pub use grind_value::{
    BrewGrindInput, BrewGrindView, GrindChip, MAX_GRIND_NUMBER, MAX_GRIND_NUMBER_LEN,
    MAX_OFF_STEP_DECIMALS, MAX_STEP_DECIMALS, ScaleRefusal, UnsavedGrind, brew_grind_view,
    brew_grind_view_json, counts_in_thirds, counts_in_thirds_json, format_grind, format_grind_json,
    grind_chips, grind_chips_json, grind_number, grind_scale_refusal, grind_scale_refusal_json,
    grind_start_from_blank, grind_text, grind_text_json, same_grind,
};
pub use grinder::{
    GrindScale, Grinder, GrinderAdd, GrinderAddKind, GrinderArchive, GrinderLibraryMigration,
    GrinderMatch, GrinderMatchKind, MigrationGate, MigrationSkip, active_grind_scale,
    active_grinder, active_grinder_json, add_another_grinder, add_another_grinder_json,
    add_grinder, add_grinder_json, archive_grinder, archive_grinder_json, clean_grinder_name,
    grinder_key, grinder_named, grinder_named_json, grinders_for_names, grinders_for_names_json,
    imported_grinder_name, match_grinders, match_grinders_json, merge_grinder_edit,
    merge_grinder_edit_json, migrate_grinder_library, migrate_grinder_library_json, names_grinder,
    restore_grinder, restore_grinder_json, same_grinder, shot_names_grinder,
};
pub use grinder_catalogue::{
    CatalogueGrinder, CatalogueGrinderInfo, CatalogueScale, GRINDER_CATALOGUE, GrinderKind,
    ScaleTier, catalogue_entry, catalogue_entry_for_name, grinder_catalogue,
    grinder_catalogue_json,
};
pub use grinder_settings::{
    GrinderApplyTarget, GrinderSettable, GrinderSettingWrite, GrinderSyncSettings, KnownPreset,
    LiveGrinderSettings, MANUAL_PRESET, PresetRef, SettableRange, SettingsRefusal,
    grinder_expected_after, grinder_reading_holds, grinder_settable_for, grinder_settings_undo,
    grinder_settings_writes, grinder_writes_summary, resolve_grinder_settings,
};
pub use history::{
    DoseSource, DoseWeighed, HistoryStats, STORED_SHOT_FORMAT_VERSION, ShotMachine, ShotMetadata,
    ShotPrivacy, ShotStatInput, StoredShot, brew_ratio, history_stats, ratio_label,
};
pub use history_export::{export_v2_json_shot, export_v2_json_shot_full};
pub use history_import::{import_legacy_tcl_shot, import_v2_json_shot};
pub use hot_water::{
    HOT_WATER_BACKSTOP_TIMEOUT_S, HOT_WATER_FIRMWARE, HOT_WATER_MAX_ML, HOT_WATER_MIN_ML,
    HOT_WATER_OLD_DEFAULT_ML, HOT_WATER_STOP_ON_SCALE_ML, HOT_WATER_TIME_MIN_S, HotWaterBasis,
    HotWaterBounds, HotWaterClamp, HotWaterContext, HotWaterDose, HotWaterFirmware, HotWaterMode,
    HotWaterTarget, StepRange, StoredHotWater, hot_water_bounds, hot_water_bounds_json,
    initial_hot_water_dose, initial_hot_water_dose_json, resolve_hot_water, resolve_hot_water_json,
    sanitize_hot_water_dose, water_limit_ml,
};
pub use ids::{
    new_container_id, new_custom_method_id, new_handoff_id, new_profile_id, new_recipe_id,
    new_run_id, new_shot_id,
};
pub use library_edit::{
    RemainingEdit, edited_remaining, edited_remaining_json, merge_bean_edit, merge_bean_edit_json,
    merge_profile_edit, merge_profile_edit_json, merge_roaster_edit, merge_roaster_edit_json,
};
pub use library_view::{
    BeanListQuery, BeanSort, FILTER_PILL_CAP, FilterPills, FilterPillsInput, ListKind,
    RoasterListQuery, RoasterListRow, RoasterListView, RoasterSort, ScoredId, SortKeyList,
    SortKeyOption, SortKeysInput, bean_list_view, bean_list_view_json, filter_pills,
    filter_pills_json, list_sort_keys, list_sort_keys_json, roaster_list_view,
    roaster_list_view_json,
};
pub use load_verdict::{
    ProfileLoadInput, ProfileLoadVerdict, SaveLoadInput, SaveLoadPlan, SaveOrigin,
    profile_load_verdict, profile_load_verdict_json, save_load_plan, save_load_plan_json,
};
pub use maintenance::{
    BurrReadout, BurrWear, MAX_COUNTED_GAP_S, MaintenanceAction, MaintenanceReadout,
    MaintenanceState, counts_toward_water, default_maintenance_state_json, maintenance_apply,
    maintenance_apply_json, maintenance_readout, maintenance_readout_json,
};
pub use milk_lead::{LeadUpdate, MilkLeadModel};
pub use milk_stop::{
    BENGLE_WIRED_LEAD, MilkDisarm, MilkDisarmReason, MilkProbeRecord, MilkReading, MilkStop,
    MilkStopCause, MilkStopConfig, MilkStopFire, MilkStopPath, MilkStopState, MilkStopWait,
    MilkTarget, ProbeBinding, ProbeSource, SteamEnd, StopOutcome, choose_path, probe_backstop_s,
};
pub use mirror_run::{
    MirrorShot, is_mirror_run_id, is_own_run, is_own_run_json, mirror_run_id, mirror_run_record,
    mirror_run_record_json, mirror_shot_ref, mirror_shot_ref_json,
};
pub use mode_tap::{
    CoffeeButton, CoffeeTap, CoffeeTapInput, MODE_START_HOLD_MS, ModeTap, ModeTapInput, coffee_tap,
    coffee_tap_json, mode_tap, mode_tap_json,
};
pub use mode_targets::{
    ModeTargetInputs, ModeTargets, READY_TOLERANCE_C, group_at_temperature, machine_not_ready,
    resolve_mode_targets, steam_at_temperature,
};
pub use oauth_callback::{CallbackOutcome, callback_outcome};
pub use profile::{
    AssembledProfile, BeverageType, Compare, ExitCondition, ExitMetric, Limiter, Profile,
    ProfileStep, Pump, TempSensor, Transition,
};
pub use profile_file::{
    MAX_PROFILES_PER_FILE, MAX_REPORTED_ERRORS, ProfileFileError, ProfileFileImport,
    ProfilesToExportInput, export_profile_file, export_profile_file_json, import_profile_file,
    import_profile_file_into, import_profile_file_json, profiles_to_export,
    profiles_to_export_json,
};
pub use profile_fingerprint::profile_fingerprint;
pub use profile_import::{
    ImportBeverageTypeInput, export_v2_json, import_beverage_type_json, import_legacy_tcl,
    import_v2_json, import_v2_json_embedded,
};
pub use profile_roast::roast_from_profile;
pub use profile_time::{ShotTimeProfile, estimated_shot_seconds, estimated_shot_seconds_json};
pub use profile_view::{
    BEVERAGE_ORDER, CHOOSER_RECENT_MAX, PickerItem, PickerRankInput, ProfileChip,
    ProfileChooserQuery, ProfileChooserView, ProfileLibraryQuery, ProfileLibraryView, ProfileRow,
    ProfileSort, ProfileStatus, profile_chooser_view, profile_chooser_view_json,
    profile_library_view, profile_library_view_json, profile_subline, rank_for_picker,
    rank_for_picker_json,
};
pub use pull_run::{
    KeyCandidate, KnownRow, ListRow, ListStep, PaceBucket, PageInput, PagePlan, PoisonEntry,
    PullTally, RowAction, RowFailure, RowOutcome, RowPlan, RunEnd, SkipReason, after_list_page,
    choose_bind, end_run, finish_run, health_probe_due, note_poison_retry, note_rate_limit, pace,
    plan_page, poison_due, pull_run_call, record_health_probe, record_row, row_failure_action,
    settle_poison,
};
pub use quick_save::{
    QuickSaveGrindUndo, QuickSaveInput, QuickSavePlan, QuickSaveProfile, QuickSaveProfileKind,
    QuickSaveProfileWrite, QuickSaveRecipeUndo, QuickSaveUndo, QuickSaveUndoInput,
    QuickSaveUndoOutcome, QuickSaveUndoPlan, quick_save_plan, quick_save_plan_json,
    quick_save_undo, quick_save_undo_json,
};
pub use recipe::{
    CoffeeRef, DecodeError, GrinderSettingsFor, HandBrew, HandWater, HandWaterTarget,
    KNOWN_RECIPE_TAGS, KNOWN_STEP_TAGS, ManualKind, ManualStep, MilkKind, PourPattern,
    PourSettings, ProfileChoice, Provenance, RECIPE_DOC_V, RecipeDoc, RecipeEntry, RecipeIcon,
    RecipeStep, RecipeYield, ShotStep, SteamStep, StepGroup, StepKind, StepKindInfo, StepKindName,
    StepTarget, Texture, Usually, VesselSnapshot, WaterAmount, WaterAmountKind, WaterStep,
    derived_step_id, json_value_eq, migrated_step_id, repair_step_ids, step_kind_info,
    step_kind_table,
};
pub use recipe_call::{RECIPE_CALL_FNS, recipe_call, recipe_call_fns};
pub use recipe_edit::{
    BrewChange, EditRefusal, RecipeEditOp, RecipeEditResult, ShotProfile, StepField, UsualCoffee,
    recipe_dirty, recipe_dirty_json, recipe_edit, recipe_edit_json, recipe_editor_view_json,
};
pub use recipe_grinder::{RecipeGrinderPick, recipe_grinder_apply, recipe_grinder_apply_json};
pub use recipe_icon::{
    RecipeIconChoice, RecipeIconDrawing, RecipeIconGroup, RecipeIconLayer, recipe_icon,
    recipe_icon_choices, recipe_icon_choices_json, recipe_icon_json,
};
pub use recipe_import::{
    ImportChoice, ImportChoices, ImportCoffee, ImportContainer, ImportGrinder, ImportLibraryFacts,
    ImportMatch, ImportOption, ImportPreview, ImportResult, ImportRow, ImportRowKind, ImportWrite,
    RecipeFileLimits, import_profile_fingerprint, recipe_file_limits_json, recipe_import_apply,
    recipe_import_apply_json, recipe_import_preview, recipe_import_preview_in,
    recipe_import_preview_json,
};
pub use recipe_lists::{
    PHONE_PICKER_ROWS, PickerLayout, PickerRole, RECIPE_MENU_MAX, RecipeChip, RecipeLibraryQuery,
    RecipeLibraryView, RecipePickerView, recipe_hub_menu, recipe_library_view,
    recipe_library_view_json, recipe_menu, recipe_menu_json, recipe_next_pin_rank,
    recipe_next_pin_rank_json, recipe_picker_view, recipe_picker_view_json,
};
pub use recipe_outside::{
    RecipeShareSheet, ShareFormat, ShareItem, ShareItemKind, recipe_share_formats,
    recipe_share_formats_json,
};
pub use recipe_pick::{
    HeadlessSource, PickFacts, PickLock, PickLockReason, PickOrigin, PickRefusal, PickRequest,
    PickRunFacts, PickTarget, PickVerdict, RunEffect, pick_verdict,
};
pub use recipe_quick_save::{
    QuickSaveRecipe, RecipeCupSave, SavedSteam, ShotOneOffs, recipe_done_save, recipe_quick_save,
};
pub use recipe_relay::{
    RECIPE_FIELDS_MAX_BYTES, RecipeLastRun, RecipeRelayFields, RecipeSaveTarget, RelayRecipePick,
    needs_de1, recipe_relay_read, recipe_relay_read_json, recipe_relay_refusal, relayed_run_view,
};
pub use recipe_rules::{
    CupDoseFrom, EndRule, MachineSession, RECIPE_MAX_SHOTS, RECIPE_MAX_WATER_STEP_G,
    RECIPE_STEP_CAP, ResolveCup, ResolvedBrew, ResolvedRecipe, ResolvedStep, ResolvedTarget,
    STEAM_STEP_MIN_S, StepEnd, WeightRule, resolve_steps, resolve_steps_json, step_end,
    step_end_json,
};
pub use recipe_run::{
    APPROACH_LEAD, ARMED_SCREEN_HOLD_MS, AbortedGroundEffect, BREW_SAMPLE_MIN_INTERVAL, BrewCue,
    BrewDebitBag, BrewDebitPlan, CaptureAuthority, CaptureCheckpoint, CaptureRevision,
    ComponentDebitPlan, DETACH_WINDOW_MS, DONE_FADE_MS, DoneCup, FlowClaim, FlowEnd,
    LiveBrewSummaryDraft, MAX_BREW_SAMPLES, MOVED_ON, OpenRunProjection, OwnedShot, OwnerRelease,
    PendingShot, PendingSteam, PendingWater, RUN_TIMEOUT_MS, RecipeRun, ResumeFacts, RunAction,
    RunActionKind, RunArm, RunClosed, RunEvent, RunNow, RunReading, RunScaleState,
    SCREEN_LONG_STEP_S, START_ON_POUR_THRESHOLD_G, SavedShot, end_reason,
};
pub use recipe_save::{
    CapturedSession, RECENT_SESSIONS, SavePlan, SavePlanRow, SaveSource, TICK_WINDOW_MS,
    recipe_from_plan, recipe_from_plan_json, save_as_recipe_plan, save_as_recipe_plan_json,
};
pub use recipe_share::{
    CREMA_RECIPE_FORMAT, CREMA_RECIPE_VERSION, ExportPlan, NEEDS_NEWER_CREMA, recipe_export_plan,
    recipe_export_plan_json,
};
pub use recipe_shot_cup::{
    MadeShot, RecipeShotView, SHOT_CUP_NAMELESS, SHOT_DOSE_LOCKED, SHOT_DOSE_OTHER_RECIPE,
    SHOT_DOSE_STEP_G, ShotDoseInput, ShotWaterFollows, ShotYieldAction, one_shot_step,
    recipe_shot_view, settle_recipe_shot, settle_recipe_shot_json, shot_cup_weighed,
    shot_dose_error, shot_to_save,
};
pub use recipe_status::{RecipeStatus, RecipeStatusRun, recipe_status};
pub use recipe_store::{
    LEGACY_FIELDS_KEY, LEGACY_STEP_KIND, MigrateCtx, StoreLoadInput, StoreLoadNotes,
    StoreLoadOutput, legacy_brew_recipe, migrate_recipe, migrate_step, recipe_store_load,
    recipe_store_load_json,
};
pub use recipe_templates::{
    DrinkProfile, DrinkProfiles, MilkOption, NO_PROFILE_ISSUE, RecipeTemplateInfo,
    SteamStepOptions, TemplateCtx, builtin_drinks, builtin_drinks_json, is_builtin_drink,
    no_profile, recipe_from_template, recipe_from_template_json, recipe_templates,
    recipe_templates_json, shot_profile_ids, shot_profile_ids_json, steam_step_options,
};
pub use recipe_update::{
    RecipeUpdateDiff, RecipeUpdateRow, apply_recipe_update, apply_recipe_update_json,
    recipe_update_diff, recipe_update_diff_json,
};
pub use recipe_validate::{
    IssueCode, IssueTier, RecipeDeviceFacts, RecipeFacts, RecipeIssue, RecipeLibraryFacts,
    SuggestedName, suggested_name, validate_recipe, validate_recipe_json,
};
pub use recipe_view::{
    AddStepView, ChainLink, ClockCounts, DetachOffer, DetailsView, DoneCard, HandBrewView,
    RecipeEditorView, RecipePage, RecipeRunView, RunClock, RunHolds, RunLead, RunPhase,
    RunScaleNote, RunScaleNoteKind, StepActions, StepClock, StepDetail, StepResult, StepStatus,
    StepView, UsuallyView, ViewUnits, WaterFollowKind, WaterFollowView, WaterMode,
    name_bean_profiles, recipe_armed_view, recipe_armed_view_json, recipe_brew_dose_step,
    recipe_chain, recipe_doc_summary, recipe_doc_summary_json, recipe_editor_view, recipe_needs,
    recipe_page, recipe_weighs_on, step_views, water_countdown_line, water_countdown_text,
};
pub use replay::{
    ReplayMeta, ReplayMetaBean, ShotStartContext, fold_meta_jsonl, fold_meta_jsonl_json,
    shot_capture_context, shot_capture_context_json,
};
pub use run_detail::{
    RunDetailPart, RunDetailRecipe, RunDetailText, RunDetailView, run_detail_view,
    run_detail_view_json,
};
pub use run_history::{
    DetachRunShot, LegacyRunView, clear_detached_run_ref, detach_run_shot, legacy_run_view,
    legacy_run_view_json, link_owned_shot, reattach_run_shot, run_add_measurement,
};
pub use run_record::{
    Measurement, MeasurementBasis, MeasurementEntry, MeasurementSource, PartDetail, PartRecord,
    PartStatus, RunPart, RunRecord, RunRef, RunStatus, WaterBasis, WaterSource,
};
pub use run_row::{RunRowTag, RunRowView, run_row_view, run_row_views_json};
pub use saver::{
    SaverBeanLine, SaverFreshness, SaverLine, SaverSnapshot, SaverTone, saver_bean_line,
    saver_bean_line_json, saver_status_lines, saver_status_lines_json,
};
pub use saver_feeds::{
    SAVER_FEED_REPLY_MAX, SAVER_FEEDS_MAX, SAVER_WIKIPEDIA_KEY, SaverFeedContent, SaverFeedItem,
    SaverFeedLink, SaverFeedProblem, SaverFeedReading, SaverHeadline, SaverRecentHeadline,
    saver_feed, saver_feed_count, saver_feed_count_json, saver_feed_due_ms, saver_feed_due_ms_json,
    saver_feed_json, saver_feed_link, saver_feed_link_json, saver_feed_name, saver_feed_refusal,
    saver_feed_refusal_json, saver_feed_row, saver_feed_row_json, saver_headlines,
    saver_headlines_json, saver_recent_headlines, saver_recent_headlines_json, saver_wikipedia,
    saver_wikipedia_json, saver_wikipedia_url, saver_wikipedia_url_json,
};
pub use saver_presence::{
    SAVER_ATTRIBUTION_WINDOW_MS, SAVER_CACHE_BYTES, SAVER_PHOTO_CAP, SaverBusyInput, SaverChange,
    SaverFrame, SaverFrameInput, SaverPresence, saver_busy, saver_busy_json, saver_dims,
    saver_frame, saver_frame_json,
};
pub use saver_weather::{
    SAVER_WEATHER_CREDIT, SAVER_WEATHER_REFRESH_MS, SAVER_WEATHER_REPLY_MAX, SaverPlace,
    SaverWeather, SaverWeatherIcon, SaverWeatherLine, saver_place_search_url,
    saver_place_search_url_json, saver_places, saver_places_json, saver_weather,
    saver_weather_due_ms, saver_weather_due_ms_json, saver_weather_json, saver_weather_line,
    saver_weather_line_json, saver_weather_url, saver_weather_url_json,
};
pub use scale_buttons::{
    BUTTON_ACTIONS, BUTTON_PILL_MS, BUTTON_PILL_WITH_ACTION_MS, ButtonAction, ButtonContext,
    ButtonMapEntry, ResolvedAction, SAME_AS_ABOVE, ScaleRole, button_actions_for,
    button_actions_for_json, button_pill_ms, default_button_action, offered_on_dose,
    resolve_button_action,
};
pub use screen_hold::{
    IdleDisplayDecision, IdleDisplayInput, KeepAwakeMode, KeepScreenAwake, ScreenHoldInput,
    holds_screen, holds_screen_json, idle_display, idle_display_json, keep_awake_effective_minutes,
    keep_awake_minute_choices,
};
pub use session::SessionTimer;
pub use setting_copy::{SettingCopy, SettingCopyInput, setting_copy, setting_copy_json};
pub use settings_import::{ImportedDe1AppSettings, import_settings_tdb};
pub use settings_import_plan::{
    SettingsImportChange, SettingsImportPlan, plan_settings_tdb_import,
};
pub use shot::{
    ABORTED_MAX_DURATION_MS, ABORTED_MAX_WEIGHT_G, MAX_SHOT_SAMPLES, STORAGE_SAMPLE_CAP,
    SampleOverlays, ShotDisposition, ShotEvent, ShotMetrics, ShotMonitor, ShotPeaks, ShotPhase,
    ShotRecord, TimedSample, aborted_max_weight_g, downsample_indices, shot_disposition,
};
pub use shot_behind::{
    BEHIND_ALPHA, BEHIND_POINTS, BehindLabel, BehindLabelInput, BehindPoint, BehindShot,
    BehindShots, GraphBehind, ShotPair, behind_curve, behind_curve_json, behind_label_json,
    can_match, graph_behind_after_use, usable_profile_id,
};
pub use shot_capture::{
    AsRunShot, CompletedShot, DoseProvenance, LockedCapture, ShotCaptureContext, ShotSelections,
    assemble_stored_shot, parse_shot_capture_context, parse_shot_selections, profile_id_of_shot,
};
pub use shot_dose::{
    DoseProvenanceInput, DoseProvenanceLine, EditedShotDose, dose_provenance_line,
    dose_provenance_line_json, dose_provenance_source, edit_shot_dose, edit_shot_dose_json,
};
pub use shot_effects::{
    BagWeight, ShotBagMove, ShotBagMoveInput, ShotDebit, ShotDebitInput, ShotEffects,
    ShotEffectsInput, shot_bag_move, shot_bag_move_json, shot_debit, shot_debit_json, shot_effects,
    shot_effects_json,
};
pub use shot_extraction::{
    EXTRACTION_HIGH_PCT, EXTRACTION_LOW_PCT, ExtractionFacts, ShotExtraction, ShotExtractionInput,
    TDS_MAX_PCT, shot_extraction, shot_extraction_json,
};
pub use shot_merge::{
    ShotMergeInput, ShotPatch, TagMarks, edited_during_fetch, mark_tag_edit, mark_tag_edit_json,
    merge_remote_shot, merge_remote_shot_json, normalize_tag, normalize_tags, normalize_tags_json,
    settle_tag_push, settle_tag_push_json, tag_push_list, tag_push_list_json, tag_union,
};
pub use shot_summary::{ShotSummary, Spark, decode_spark, shot_summary, shot_summary_json};
pub use start_policy::{
    FLOW_NOT_ENTERED_MESSAGE, ScaleRecovery, ScaleRequiredInput, ScaleRequiredNotice,
    StartHintInput, StartPolicy, StartPolicyInput, ghc_byte, group_head_button,
    scale_required_notice, scale_required_notice_json, start_hint, start_hint_json, start_policy,
    start_policy_json,
};
pub use steam::{
    MAX_STEAM_SAMPLES, STEAM_ECO_DELAY, STEAM_ECO_TEMPERATURE_C, SteamClogReason, SteamEvent,
    SteamMonitor, SteamRecord, SteamSample, steam_eco_delay_minutes, steam_is_flowing,
};
pub use steam_calc::{
    AddPointError, CalibrationPoint, CalibrationSource, DEFAULT_FINISH_C, MAX_STOPS, MILK_MIN_G,
    MachineSteam, STEAM_FINISHES_C, STEAM_TIME_MAX_S, STEAM_TIME_MIN_S, SteamCalcError,
    SteamCalibration, SteamCalibrationDoc, SteamStopBy, SteamStopRecord, SteamTime, SteamTimeModel,
    steam_time, steam_time_needed,
};
pub use steam_input::{
    NEW_WEIGH_G, SteamInput, SteamNotSet, SteamRan, SteamSetTo, SteamStepTime, SteamStepView,
    SteamTimeSource, SteamWeigh,
};
pub use step_weight::{SKIP_EVIDENCE_MAX_AGE, SKIP_RETRY_AFTER, SKIP_RETRY_MAX, StepWeightExit};
pub use stolen_serials::{
    STOLEN_SERIALS_REFRESH_MS, STOLEN_SERIALS_URL, parse_stolen_serials, serial_on_stolen_list,
    stolen_serials_list_is_valid, stolen_serials_refresh_due,
};
pub use stop::{
    AutoStop, STOP_WEIGHT_BEFORE, StopCapture, StopConfig, StopReason, StopTargets,
    sav_counts_volume,
};
pub use sync_failure::{
    AccountBlockReason, RETRY_AFTER_CAP_MS, SyncFailure, SyncOperation, SyncService,
    classify_sync_failure, classify_sync_failure_json, parse_retry_after, rate_limit_wait_ms,
};
pub use sync_run::{
    AccountChange, AttentionReason, BlockReason, PartialReason, RunOutcome, SyncHealth, WaitReason,
    account_change_action, reconnect_notice_due, reconnect_notice_due_json, sync_health_after_run,
    sync_health_after_run_json,
};
pub use tank::{
    DEFAULT_REFILL_POINT_MM, LowWaterMonitor, REFILL_POINT_MAX_MM, REFILL_POINT_MIN_MM,
    REFILL_SOON_MARGIN_MM, SENSOR_OFFSET_MM, TANK_FULL_ML, TANK_LEVEL_SMOOTHING_TAU_S,
    TANK_MM_TO_ML, TankLevelSmoother, WATER_WARN_DEFAULT_ML, WATER_WARN_REARM_ML, WaterConstants,
    clamp_refill_point_mm, refill_soon, water_constants, water_tank_depth_mm, water_tank_ml,
    water_tank_percent,
};
pub use units::{
    WeightUnit, bar_to_psi, celsius_to_fahrenheit, fahrenheit_to_celsius, fl_oz_to_ml, grams_to_oz,
    ml_to_fl_oz, oz_to_grams, psi_to_bar,
};
pub use visualizer_catalogue::{
    CatalogueAutofill, CatalogueCoffeeBag, CatalogueField, CataloguePage, CataloguePick,
    CataloguePickRoaster, CatalogueRoaster, CatalogueRoasterAutofill, CatalogueRoasterPage,
    catalogue_autofill, catalogue_autofill_json, catalogue_clashes, catalogue_clashes_json,
    catalogue_pick, catalogue_pick_json, catalogue_roaster_autofill,
    catalogue_roaster_autofill_json, catalogue_roaster_clashes, catalogue_roaster_clashes_json,
    find_catalogue_roaster, parse_catalogue_coffee_bags, parse_catalogue_coffee_bags_json,
    parse_catalogue_roasters, parse_catalogue_roasters_json, roaster_match_key,
};
pub use visualizer_error::{
    AUTH_PARK_MS, DELETE_PARK_MS, MAX_QUEUE_ATTEMPTS, QueueDecision, QueueOp, RefreshFailure,
    VISUALIZER_DEFAULT_DAILY_LIMIT, VisualizerCallError, classify_token_refresh_failure,
    is_recoverable, retry_backoff_ms, upload_refused_no_samples, upload_refused_shot,
    visualizer_queue_decision, visualizer_queue_decision_json, visualizer_quota_limit,
};
pub use visualizer_gate::{
    RemoteDeleteInput, ShotPushInput, UploadHold, can_delete_remote, can_delete_remote_json,
    can_push_shots, can_push_shots_json, direction_pulls, direction_pushes, uploads_held,
};
pub use visualizer_sync::{
    BeanReconcileAction, GuardedVisualizerPrefs, LocalShotRef, PulledBag, ReconcileAction,
    RoasterReconcileAction, WireShot, guard_restored_visualizer_prefs,
    guard_restored_visualizer_prefs_json, pull_covers_attempt, reconcile_beans_json,
    reconcile_pulled_bags, reconcile_roasters, reconcile_roasters_json, reconcile_shots,
    reconcile_shots_json, shot_upload_key, signature_for_bean, signature_for_roaster,
    signature_for_shot,
};
pub use visualizer_wire::{
    BagWire, RoasterWire, ShotPatchInputs, VISUALIZER_PREMIUM_SHOT_FIELDS, VISUALIZER_SHOT_FIELDS,
    bean_from_wire, bean_from_wire_json, bean_to_wire, bean_to_wire_json, rating_to_flavor,
    roast_level_from_wire, roast_level_to_wire, roaster_from_wire, roaster_from_wire_json,
    roaster_to_wire, roaster_to_wire_json, samples_from_visualizer_detail,
    samples_from_visualizer_detail_json, visualizer_shot_patch, visualizer_shot_patch_for_account,
    visualizer_shot_patch_json, wire_shot_from_detail, wire_shot_from_detail_json,
};
pub use volume::{LineFreqDetector, VolumeIntegrator};
pub use wake_schedule::{
    FirmwareWakeWindowPlan, firmware_wake_window_plan, firmware_wake_window_plan_json,
    schedule_next_due, schedule_next_due_json,
};
pub use warmup::{
    TimeToReadyView, TtrCopy, TtrSource, TtrStatus, TtrTick, WarmupModel, WarmupRow,
    time_to_ready_copy, time_to_ready_copy_json, time_to_ready_tick, time_to_ready_tick_json,
    typical_warmup_s,
};
pub use water::{WaterEvent, WaterMonitor, WaterRecord, WaterSessionKind};
pub use water_pour::{WaterPourSource, WaterPourStatus, WaterPourView};
pub use webhook::{
    HeldWebhook, WebhookEvents, WebhookTargetInput, WebhookUrlVerdict, webhook_restore_hold,
    webhook_restore_hold_json, webhook_target, webhook_target_json, webhook_url_verdict,
    webhook_url_verdict_json,
};
pub use weight_chip::{
    DosePresence, TARGETS_WOULD_SHIFT, WEIGHT_CHIP_AFTER_SHOT_MS, WeightChip, WeightChipContext,
    WeightChipShows, WeightChipView, WeightTileAct, WeightTileInput, WeightTileRecipe,
    WeightTileTap, weight_chip_json, weight_tile_tap, weight_tile_tap_json,
};
pub use weight_gate::{WeightSpikeGate, WeightVerdict};
pub use widget::{
    WidgetAction, WidgetButton, WidgetClock, WidgetPanel, WidgetPower, WidgetPowerStatus,
    WidgetRun, WidgetShot, WidgetSnapshot, WidgetTone, WidgetUnits, WidgetView, widget_record,
    widget_record_json, widget_view, widget_view_json,
};
pub use yield_target::{
    FALLBACK_RATIO, YieldMode, YieldTarget, resolve_yield_g, resolve_yield_g_json,
    switch_yield_mode, switch_yield_mode_json,
};
