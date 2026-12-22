import { invoke } from "@tauri-apps/api/core";

export interface ImageItemDto {
  id: number;
  name: string;
  path: string;
  widthPx: number;
  heightPx: number;
  widthCm: number;
  heightCm: number;
  category: string;
  categoryConfidence: number;
  categoryAlternatives: [string, number][];
  quality: string;
  qualityConfidence: number;
  thumbUrl: string;
}

export interface RollPackRequest {
  folder: string;
  larguraCm: number;
  margemCm: number;
  espacoCm: number;
  threshold: number;
  stepPx: number;
  allowRotate: boolean;
  outputName: string;
  performanceMode: "fast" | "balanced" | "quality";
  labelPosition: string;
  labelDate: string;
  labelTextColor: [number, number, number, number];
}

export interface RollPackSummary {
  outputPath: string;
  outputPaths: string[];
  packedCount: number;
  requestedCount: number;
  finalWidthPx: number;
  finalHeightPx: number;
  finalWidthCm: number;
  finalHeightCm: number;
  yieldPct: number;
  wastePct: number;
  usefulAreaM2: number;
  totalAreaM2: number;
  elapsedSeconds: number;
  previewVersion: number;
}

export interface LogEntry {
  text: string;
  level: "muted" | "info" | "ok" | "warn" | "err" | string;
}

export async function loadImagesFromFolder(params: {
  folder: string;
  larguraCm: number;
  margemCm: number;
  threshold: number;
}): Promise<ImageItemDto[]> {
  return invoke<ImageItemDto[]>("load_images_from_folder", params);
}

export async function listCategories(): Promise<string[]> {
  return invoke<string[]>("list_categories");
}

export async function updateItemCategory(
  itemId: number,
  category: string,
  learn = true
): Promise<boolean> {
  return invoke<boolean>("update_item_category", { itemId, category, learn });
}

export async function updateItemQuality(
  itemId: number,
  quality: string,
  learn = true
): Promise<boolean> {
  return invoke<boolean>("update_item_quality", { itemId, quality, learn });
}

export async function clearFolderCache(folder: string): Promise<string> {
  return invoke<string>("clear_folder_cache", { folder });
}

export async function runRollPacker(
  request: RollPackRequest
): Promise<RollPackSummary> {
  return invoke<RollPackSummary>("run_roll_packer_cmd", { request });
}

export async function cancelCurrentTask(): Promise<void> {
  return invoke<void>("cancel_current_task");
}

// ── Central de Inteligência & Categorias ─────────────────────────────────────

export interface CategoryInfoDto {
  name: string;
  sampleCount: number;
  folderPath: string;
}

export interface ClassifierOverviewDto {
  trainingDir: string;
  cacheExists: boolean;
  cacheSizeKb: number;
  totalCategories: number;
  totalSamples: number;
  categories: CategoryInfoDto[];
  rules: Record<string, string[]>;
}

export interface TestLabDiagnosticDto {
  filename: string;
  previewUrl: string;
  category: string;
  categoryConfidence: number;
  alternatives: [string, number][];
  ruleMatched: string | null;
  quality: string;
  qualityConfidence: number;
  aspectRatio: number;
  widthCm: number;
  heightCm: number;
  fillRatioPct: number;
  contourComplexity: number;
  edgeDensityPct: number;
  sharpnessTenengrad: number;
  sharpnessLaplacianNorm: number;
}

export async function getClassifierOverview(): Promise<ClassifierOverviewDto> {
  return invoke<ClassifierOverviewDto>("get_classifier_overview");
}

export async function addClassifierCategory(name: string): Promise<boolean> {
  return invoke<boolean>("add_classifier_category", { name });
}

export async function renameClassifierCategory(
  oldName: string,
  newName: string
): Promise<boolean> {
  return invoke<boolean>("rename_classifier_category", { oldName, newName });
}

export async function deleteClassifierCategory(name: string): Promise<boolean> {
  return invoke<boolean>("delete_classifier_category", { name });
}

export async function saveKeywordRule(
  category: string,
  keywords: string[]
): Promise<boolean> {
  return invoke<boolean>("save_keyword_rule", { category, keywords });
}

export async function changeTrainingDir(newDir: string): Promise<boolean> {
  return invoke<boolean>("change_training_dir", { newDir });
}

export async function forceRetrainClassifier(): Promise<string> {
  return invoke<string>("force_retrain_classifier");
}

export async function clearClassifierCache(): Promise<string> {
  return invoke<string>("clear_classifier_cache");
}

export async function diagnoseTestImage(
  imagePath: string
): Promise<TestLabDiagnosticDto> {
  return invoke<TestLabDiagnosticDto>("diagnose_test_image", { imagePath });
}

export interface SystemMetricsDto {
  cpuPct: number;
  appRamMb: number;
  sysRamUsedGb: number;
  sysRamTotalGb: number;
  activeThreads: number;
  totalThreads: number;
  loadedImages: number;
}

export async function getSystemMetrics(): Promise<SystemMetricsDto> {
  return invoke<SystemMetricsDto>("get_system_metrics");
}

export async function teachTestImage(
  category: string,
  quality: string
): Promise<boolean> {
  return invoke<boolean>("teach_test_image", { category, quality });
}

export interface CategoryScore {
  category: string;
  correct: number;
  evaluated: number;
  unreadable: number;
}

export function evaluateCategories(folder: string): Promise<CategoryScore[]> {
  return invoke("evaluate_categories", { folder });
}
