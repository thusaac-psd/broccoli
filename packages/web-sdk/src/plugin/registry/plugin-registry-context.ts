import { createContext } from 'react';

import type {
  ActivePluginManifest,
  ComponentBundle,
  PluginFailure,
  PluginModule,
  RouteConfig,
  SlotConfig,
} from '@/plugin/types';

// Plugin Registry Context
export interface PluginRegistryContextValue {
  plugins: Map<string, ActivePluginManifest>;
  components: ComponentBundle;
  routes: RouteConfig[];
  isLoading: boolean;
  loadPlugin: (
    manifest: ActivePluginManifest,
    module: PluginModule,
  ) => Promise<void>;
  loadAllPlugins: () => Promise<void>;
  unloadPlugin: (pluginId: string) => Promise<void>;
  reloadPlugin: (pluginId: string) => Promise<void>;
  reloadAllPlugins: () => Promise<void>;
  getSlots: (slotName: string) => SlotConfig[];
  errors: Map<string, Error>;
  /** The plugins that did not load, one being tried again included. */
  failedPlugins: ActivePluginManifest[];
  /** Tell the host app something of a plugin's broke. */
  reportFailure: (failure: PluginFailure) => void;
}

export const PluginRegistryContext =
  createContext<PluginRegistryContextValue | null>(null);
