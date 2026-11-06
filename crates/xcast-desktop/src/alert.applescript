use framework "AppKit"
use scripting additions

on run argv
  set alertApp to current application's NSApplication's sharedApplication()
  alertApp's setActivationPolicy:(current application's NSApplicationActivationPolicyAccessory)
  alertApp's activateIgnoringOtherApps:true
  set theAlert to current application's NSAlert's alloc()'s init()
  theAlert's setMessageText:(item 1 of argv)
  theAlert's setInformativeText:(item 2 of argv)
  if (item 8 of argv) is not "" then
    set alertIcon to current application's NSImage's alloc()'s initWithContentsOfFile:(item 8 of argv)
    if alertIcon is not missing value then theAlert's setIcon:alertIcon
  end if
  theAlert's addButtonWithTitle:(item 3 of argv)
  theAlert's addButtonWithTitle:(item 4 of argv)
  set dismissButton to (theAlert's buttons()'s objectAtIndex:1)
  dismissButton's setKeyEquivalent:(ASCII character 27)
  if (item 6 of argv) is "destructive" then
    set primaryButton to (theAlert's buttons()'s objectAtIndex:0)
    primaryButton's setHasDestructiveAction:true
  end if
  if (item 7 of argv) is "destructive" then
    set dismissButton to (theAlert's buttons()'s objectAtIndex:1)
    dismissButton's setHasDestructiveAction:true
  end if
  if (item 5 of argv) is "true" then
    set checkbox to current application's NSButton's checkboxWithTitle:"Do not show this message again" target:(missing value) action:(missing value)
    theAlert's setAccessoryView:checkbox
  end if
  set answer to theAlert's runModal()
  set remembered to false
  if (item 5 of argv) is "true" then
    set remembered to (checkbox's state() as integer) is 1
  end if
  if (answer as integer) is 1000 then
    return "true," & remembered
  else
    return "false," & remembered
  end if
end run
