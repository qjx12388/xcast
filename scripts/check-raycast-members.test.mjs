import test from 'node:test';
import assert from 'node:assert/strict';

import {
  expectedMemberPaths,
  missingRuntimeMembers,
} from './check-raycast-members.mjs';

test('ignores type-only namespaces as runtime roots', () => {
  const declaration = `
    export declare namespace OnlyTypes {
      export type Props = { value: string };
    }
  `;

  assert.deepEqual([...expectedMemberPaths(declaration)], []);
});

test('follows nested typeof members to their value declaration', () => {
  const declaration = `
    declare interface ActionMembers {
      InstallMCPServer: typeof InstallMCPServer;
    }
    export declare const Action: FunctionComponent<ActionProps> & ActionMembers;
  `;

  assert.deepEqual([...expectedMemberPaths(declaration)], ['Action.InstallMCPServer']);
  assert.deepEqual(missingRuntimeMembers(declaration, {
    Action: { InstallMCPServer: () => {} },
  }), []);
});

test('reports a missing nested runtime member', () => {
  const declaration = `
    declare interface ActionMembers {
      InstallMCPServer: typeof InstallMCPServer;
    }
    export declare const Action: FunctionComponent<ActionProps> & ActionMembers;
  `;

  assert.deepEqual(missingRuntimeMembers(declaration, { Action: {} }), [
    'Action.InstallMCPServer',
  ]);
});

test('uses the typeof target for aliases instead of the property name', () => {
  const declaration = `
    declare interface ActionPanelMembers {
        Item: typeof Action;
    }
    declare interface ActionMembers {
        Style: typeof ActionStyle;
    }
    export declare const Action: FunctionComponent<ActionProps> & ActionMembers;
    export declare const ActionPanel: FunctionComponent<ActionPanelProps> & ActionPanelMembers;
  `;

  assert.deepEqual([...expectedMemberPaths(declaration)].sort(), [
    'Action.Style',
    'ActionPanel.Item',
    'ActionPanel.Item.Style',
  ]);
});

test('checks value-bearing exported namespaces and inline component/enum members', () => {
  const declaration = `
    export declare namespace Widget {
      export type Props = { isLoading: boolean };
      const EmptyState: FunctionComponent<EmptyStateProps>;
      const Gauges: FunctionComponent<GaugesProps> & {
        Item: FunctionComponent<GaugesItemProps>;
        Variant: typeof WidgetGaugesVariant;
      };
      export namespace Gauges {
        export type Props = GaugesProps;
      }
    }
  `;

  assert.deepEqual([...expectedMemberPaths(declaration)].sort(), [
    'Widget.EmptyState',
    'Widget.Gauges',
    'Widget.Gauges.Item',
    'Widget.Gauges.Variant',
  ]);
  assert.deepEqual(missingRuntimeMembers(declaration, {
    Widget: { EmptyState: () => {}, Gauges: { Variant: { Ring: 'ring' } } },
  }), ['Widget.Gauges.Item']);
});

test('treats a defined getter returning undefined as present', () => {
  const declaration = `
    export declare namespace OAuth {
      const clientIdMetadataDocument: string;
      const missingKey: string;
    }
  `;
  const runtime = {
    OAuth: {
      get clientIdMetadataDocument() { return undefined; },
    },
  };

  assert.deepEqual(missingRuntimeMembers(declaration, runtime), ['OAuth.missingKey']);
});
