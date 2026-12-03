import type { ComponentType, ReactNode } from 'react';

type Children = { children?: ReactNode };
type ImageLike = string | { source: string; tintColor?: string; fallback?: string; mask?: string };
type Shortcut = { modifiers: ('cmd' | 'ctrl' | 'alt' | 'shift')[]; key: string };
type Actions = { actions?: ReactNode };
type Component<P> = ComponentType<P & Children>;
type Item = { id?: string; title: string; subtitle?: string; icon?: ImageLike; accessories?: {text?: string; icon?: ImageLike; tooltip?: string}[] } & Actions;
export const List: Component<Actions & { isLoading?: boolean; filtering?: boolean; isShowingDetail?: boolean; searchText?: string; searchBarPlaceholder?: string; selectedItemId?: string; onSearchTextChange?: (text: string) => void; onSelectionChange?: (id: string | null) => void }> & {
  Item: Component<Item>; Section: Component<{title?: string}>; EmptyView: Component<{title?: string; description?: string; icon?: ImageLike}>;
};
export const Detail: Component<Actions & {markdown?: string; isLoading?: boolean}>;
export const Grid: Component<Actions & {columns?: number; isLoading?: boolean; onSearchTextChange?: (text: string) => void}> & { Item: Component<Item & {content: ImageLike}>; Section: Component<{title?: string}> };
type Field = {id: string; title?: string; error?: string; placeholder?: string};
type TextField = Field & {value?: string; defaultValue?: string; onChange?: (value: string) => void};
export const Form: Component<Actions & {isLoading?: boolean}> & {
  TextField: Component<TextField>; TextArea: Component<TextField>;
  Checkbox: Component<Field & {label: string; value?: boolean; onChange?: (value: boolean) => void}>;
  Dropdown: Component<Field & {value?: string; onChange?: (value: string) => void}> & {Item: Component<{value: string; title: string}>};
  FilePicker: Component<Field & {value?: string[]; allowMultipleSelection?: boolean; canChooseDirectories?: boolean; canChooseFiles?: boolean; onChange?: (paths: string[]) => void}>;
  Separator: Component<Record<string, never>>;
};
type ActionProps = {title: string; icon?: ImageLike; shortcut?: Shortcut; onAction?: () => unknown};
export const Action: Component<ActionProps> & {
  CopyToClipboard: Component<{title?: string; content: string; shortcut?: Shortcut}>;
  Paste: Component<{title?: string; content: string; shortcut?: Shortcut}>;
  OpenInBrowser: Component<{title?: string; url: string; shortcut?: Shortcut}>;
  SubmitForm: Component<{title?: string; onSubmit: (values: Record<string, unknown>) => unknown}>;
  Push: Component<{title: string; target: ReactNode}>;
};
export const ActionPanel: Component<{title?: string}> & { Section: Component<{title?: string}>; Submenu: Component<{title: string}> };
export const Clipboard: {
  copy(content: string | {text?: string; html?: string; file?: string}, options?: {concealed?: boolean; transient?: boolean}): Promise<void>;
  paste(content: string, options?: {closeMainWindow?: boolean}): Promise<void>;
  readText(options?: {offset?: number}): Promise<string>;
  read(options?: {offset?: number}): Promise<{text?: string; html?: string; file?: string}>;
  clear(): Promise<void>;
};
export const LocalStorage: {getItem<T = string>(key: string): Promise<T | undefined>; setItem(key: string, value: string | number | boolean): Promise<void>; removeItem(key: string): Promise<void>; clear(): Promise<void>; allItems<T = Record<string, string>>(): Promise<T>};
export class Cache { constructor(options?: {namespace?: string}); get(key: string): string | undefined; set(key: string, value: string): void; has(key: string): boolean; remove(key: string): void; clear(): void }
export function open(target: string, application?: string): Promise<void>;
export function showInFinder(path: string): Promise<void>;
export function getSelectedText(): Promise<string>;
export function getPreferenceValues<T = Record<string, string | boolean>>(): T;
export function openExtensionPreferences(): Promise<void>;
export function openCommandPreferences(): Promise<void>;
export function closeMainWindow(options?: {clearRootSearch?: boolean}): Promise<void>;
export function showHUD(title: string): Promise<void>;
export function confirmAlert(options: {title: string; message?: string; primaryAction?: {title: string}; dismissAction?: {title: string}}): Promise<boolean>;
export class Toast {static Style: {Success: string; Failure: string; Animated: string}; title: string; message?: string; hide(): Promise<void>}
export function showToast(options: {style?: string; title: string; message?: string}): Promise<Toast>;
export const AI: {Model: Readonly<Record<string, string>>; ask(prompt: string, options?: {model?: string; creativity?: number; signal?: AbortSignal}): Promise<string>};
export const Icon: Readonly<Record<string, string>>;
export const Color: Readonly<Record<string, string>>;
export const environment: Readonly<{extensionName: string; commandName: string; assetsPath: string; supportPath: string; isDevelopment: boolean; appearance: 'light' | 'dark'; launchType: string}>;
export const LaunchType: {UserInitiated: string; Background: string};
export function useNavigation(): {push(element: ReactNode): void; pop(): void};
export function useId(): string;

export type CommandInterval = `${number}${'s' | 'm' | 'h' | 'd'}`;

export type MenuBarExtraItemProps = {
  title: string;
  subtitle?: string;
  tooltip?: string;
  icon?: ImageLike;
  shortcut?: Shortcut;
  onAction?: (event: { type: 'left-click' | 'right-click' }) => unknown;
  alternate?: ReactNode;
};

export const MenuBarExtra: Component<{
  title?: string;
  icon?: ImageLike;
  tooltip?: string;
  isLoading?: boolean;
}> & {
  Item: Component<MenuBarExtraItemProps>;
  Section: Component<{ title?: string }>;
  Submenu: Component<{ title: string; icon?: ImageLike }>;
  Separator: Component<Record<string, never>>;
};

export interface ToolDefinition {
  name: string;
  title?: string;
  description?: string;
  icon?: string;
  functionalities?: string[];
}

export type XCastPermission =
  | 'clipboard.read'
  | 'clipboard.write'
  | 'browser.open'
  | 'files.read';

export interface XCastOAuthProvider {
  id: string;
  clientId: string;
  authorizationEndpoint: string;
  tokenEndpoint: string;
  revocationEndpoint?: string;
  scopes?: string[];
  api?: { origin: string; pathPrefix: string; methods: string[] }[];
}
