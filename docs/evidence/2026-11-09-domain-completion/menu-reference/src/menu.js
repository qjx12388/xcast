import React from 'react';
import {MenuBarExtra} from '@raycast/api';
export default function Command() {
 return React.createElement(MenuBarExtra,{title:'XCast Separators',tooltip:'XCast owned separator reference'},
  React.createElement(MenuBarExtra.Section,null,React.createElement(MenuBarExtra.Separator)),
  React.createElement(MenuBarExtra.Item,{title:'First'}),
  React.createElement(MenuBarExtra.Section,null,React.createElement(MenuBarExtra.Separator)),
  React.createElement(MenuBarExtra.Item,{title:'Second'}),
  React.createElement(MenuBarExtra.Section,{title:'Separator Heading'},React.createElement(MenuBarExtra.Separator)),
  React.createElement(MenuBarExtra.Item,{title:'Last'}),
  React.createElement(MenuBarExtra.Section,null,React.createElement(MenuBarExtra.Separator)));
}
