#import <AppKit/AppKit.h>
#import <objc/runtime.h>

@interface XCastAXNode : NSAccessibilityElement
@property(copy) NSDictionary *model;
@property NSRect hitFrame;
@end

// GPUI 0.2.2 has no semantic tree. Keep native element identities stable between frames.
static NSMutableArray *events;
static NSMutableDictionary *windows;
static char stateKey;
static char notificationKey;
static char hitTestKey;
static IMP originalCanBecomeKey;
static IMP originalCanBecomeMain;
static BOOL canBecomeKey(id object, SEL selector) {
    return !objc_getAssociatedObject(object, &notificationKey) && ((BOOL (*)(id, SEL))originalCanBecomeKey)(object, selector);
}
static BOOL canBecomeMain(id object, SEL selector) {
    return !objc_getAssociatedObject(object, &notificationKey) && ((BOOL (*)(id, SEL))originalCanBecomeMain)(object, selector);
}
void xcast_ax_prepare_notification(void) {
    for (NSWindow *window in NSApp.windows) {
        if (![window.title isEqualToString:@"XCast Notification"]) continue;
        objc_setAssociatedObject(window, &notificationKey, @YES, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
        if (!originalCanBecomeKey) {
            // GPUI makes every panel key/main-capable; passive toasts must retain launcher focus.
            Class nativeClass = object_getClass(window);
            Method key = class_getInstanceMethod(nativeClass, @selector(canBecomeKeyWindow));
            Method main = class_getInstanceMethod(nativeClass, @selector(canBecomeMainWindow));
            originalCanBecomeKey = method_getImplementation(key);
            originalCanBecomeMain = method_getImplementation(main);
            class_replaceMethod(nativeClass, @selector(canBecomeKeyWindow), (IMP)canBecomeKey, method_getTypeEncoding(key));
            class_replaceMethod(nativeClass, @selector(canBecomeMainWindow), (IMP)canBecomeMain, method_getTypeEncoding(main));
        }
    }
}
static id focusedElement(id object, SEL selector) {
    NSWindow *window = [object isKindOfClass:[NSWindow class]] ? object : [object window];
    if (!window.isKeyWindow) return nil;
    NSDictionary *state = objc_getAssociatedObject(object, &stateKey);
    NSString *focus = state[@"focus"];
    return focus ? state[@"nodes"][focus] : nil;
}
static void attachFocus(id object, NSDictionary *state) {
    Class original = object_getClass(object);
    // GPUI owns the native class and its dealloc path; never change an instance's isa.
    class_addMethod(original, @selector(accessibilityFocusedUIElement), (IMP)focusedElement, "@@:");
    objc_setAssociatedObject(object, &stateKey, state, OBJC_ASSOCIATION_RETAIN_NONATOMIC);
}

static id hitTest(id object, SEL selector, NSPoint point) {
    NSDictionary *state = objc_getAssociatedObject(object, &stateKey);
    id hit = nil;
    CGFloat area = CGFLOAT_MAX;
    for (XCastAXNode *node in state[@"roots"]) {
        NSRect frame = node.hitFrame;
        CGFloat candidate = frame.size.width * frame.size.height;
        if (candidate > 0 && candidate <= area && NSPointInRect(point, frame)) {
            hit = node;
            area = candidate;
        }
    }
    if (hit) return hit;
    IMP original = [objc_getAssociatedObject(object_getClass(object), &hitTestKey) pointerValue];
    return original ? ((id (*)(id, SEL, NSPoint))original)(object, selector, point) : nil;
}

static void attachHitTest(id object) {
    Class nativeClass = object_getClass(object);
    if (objc_getAssociatedObject(nativeClass, &hitTestKey)) return;
    Method method = class_getInstanceMethod(nativeClass, @selector(accessibilityHitTest:));
    IMP original = method_getImplementation(method);
    objc_setAssociatedObject(nativeClass, &hitTestKey, [NSValue valueWithPointer:original], OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    class_replaceMethod(nativeClass, @selector(accessibilityHitTest:), (IMP)hitTest, method_getTypeEncoding(method));
}

@implementation XCastAXNode
- (void)send:(NSString *)action value:(id)value {
    if (!events) events = [NSMutableArray new];
    NSMutableDictionary *event = [@{@"id": self.model[@"id"], @"action": action, @"scene": self.model[@"scene"]} mutableCopy];
    if (self.model[@"focusScene"]) event[@"focusScene"] = self.model[@"focusScene"];
    if (value) event[@"value"] = value;
    [events addObject:event];
    [event release];
}
- (BOOL)accessibilityPerformPress {
    if (![self.model[@"press"] boolValue]) return NO;
    [self send:@"press" value:nil]; return YES;
}
- (BOOL)accessibilityPerformPick {
    if (![self.model[@"editable"] boolValue] && ![self.model[@"press"] boolValue]) return NO;
    [self send:@"focus" value:nil]; return YES;
}
- (BOOL)isAccessibilityFocused {
    NSView *view = self.accessibilityParent;
    return view.window.isKeyWindow && [self.model[@"focused"] boolValue];
}
- (void)setAccessibilityFocused:(BOOL)value {
    if (value && ([self.model[@"editable"] boolValue] || [self.model[@"press"] boolValue]))
        [self send:@"focus" value:nil];
}
- (BOOL)isAccessibilitySelected { return [self.model[@"selected"] boolValue]; }
- (BOOL)isAccessibilityEnabled { return YES; }
- (id)accessibilityValue { return self.model[@"value"] ?: @""; }
- (void)setAccessibilityValue:(id)value {
    if ([self.model[@"editable"] boolValue] && [value isKindOfClass:[NSString class]])
        [self send:@"set" value:value];
}
- (BOOL)isAccessibilitySelectorAllowed:(SEL)selector {
    if (selector == @selector(setAccessibilityValue:)) return [self.model[@"editable"] boolValue];
    if (selector == @selector(accessibilityPerformPress)) return [self.model[@"press"] boolValue];
    if (selector == @selector(accessibilityPerformPick)) return [self.model[@"editable"] boolValue] || [self.model[@"press"] boolValue];
    if (selector == @selector(setAccessibilityFocused:)) return [self.model[@"editable"] boolValue] || [self.model[@"press"] boolValue];
    return [super isAccessibilitySelectorAllowed:selector];
}
- (NSRange)accessibilitySelectedTextRange {
    return NSMakeRange([self.model[@"selectionStart"] unsignedIntegerValue],
                       [self.model[@"selectionLength"] unsignedIntegerValue]);
}
- (void)setAccessibilitySelectedTextRange:(NSRange)range {
    if ([self.model[@"editable"] boolValue]) [self send:@"selection" value:@[@(range.location), @(range.length)]];
}
- (NSString *)accessibilitySelectedText {
    if ([self.accessibilitySubrole isEqualToString:NSAccessibilitySecureTextFieldSubrole]) return @"";
    id text = self.accessibilityValue;
    if (![text isKindOfClass:[NSString class]]) return @"";
    NSRange range = self.accessibilitySelectedTextRange;
    return NSMaxRange(range) <= [text length] ? [text substringWithRange:range] : @"";
}
- (NSInteger)accessibilityNumberOfCharacters {
    id text = self.accessibilityValue;
    return [text isKindOfClass:[NSString class]] ? [text length] : 0;
}
- (NSString *)accessibilityStringForRange:(NSRange)range {
    id text = self.accessibilityValue;
    if (![text isKindOfClass:[NSString class]]) return @"";
    return NSMaxRange(range) <= [text length] ? [text substringWithRange:range] : @"";
}
- (void)dealloc { [_model release]; [super dealloc]; }
@end

static NSRect screenFrame(NSView *view, double x, double y, double width, double height) {
    NSRect local = NSMakeRect(x, view.isFlipped ? y : view.bounds.size.height - y - height, width, height);
    return [view.window convertRectToScreen:[view convertRect:local toView:nil]];
}

void xcast_ax_frame(const char *title, const char *identifier, double x, double y, double width, double height,
                    double hitX, double hitY, double hitWidth, double hitHeight) {
    NSDictionary *context = windows[[NSString stringWithUTF8String:title]];
    NSView *view = [context[@"host"] pointerValue];
    XCastAXNode *node = context[@"nodes"][[NSString stringWithUTF8String:identifier]];
    if (!view || !node) return;
    // VoiceOver needs full offscreen geometry to navigate and focus/scroll to the next control.
    node.accessibilityFrame = screenFrame(view, x, y, width, height);
    node.hitFrame = screenFrame(view, hitX, hitY, hitWidth, hitHeight);
}

int xcast_ax_prepare_update(const char *title, int layout) {
    if (!title) return 0;
    @autoreleasepool {
        NSString *windowKey = [NSString stringWithUTF8String:title];
        NSWindow *window = nil;
        for (NSWindow *candidate in NSApp.windows)
            if ([candidate.title isEqualToString:windowKey]) { window = candidate; break; }
        if (!window) return 0;
        if (!layout && window.isVisible && !window.isMiniaturized) return 0;
        NSDictionary *context = windows[windowKey];
        if (context && [context[@"host"] pointerValue] == window.contentView && context[@"snapshot"]) {
            return 1;
        }
        return 2;
    }
}

void xcast_ax_update(const char *json) {
    if (!json) return;
    @autoreleasepool {
        NSData *data = [NSData dataWithBytesNoCopy:(void *)json length:strlen(json) freeWhenDone:NO];
        NSDictionary *state = [NSJSONSerialization JSONObjectWithData:data options:0 error:nil];
        NSWindow *window = nil;
        for (NSWindow *candidate in NSApp.windows)
            if ([candidate.title isEqualToString:state[@"window"]]) { window = candidate; break; }
        if (!window || !state) return;
        // Visible windows publish semantics together with their rendered hit targets.
        if (state[@"layout"] && ![state[@"layout"] boolValue] && window.isVisible && !window.isMiniaturized) return;
        NSView *view = window.contentView;
        if (!windows) windows = [NSMutableDictionary new];
        NSString *windowKey = state[@"window"];
        NSMutableDictionary *context = windows[windowKey];
        if (!context || [context[@"host"] pointerValue] != view) {
            context = [NSMutableDictionary dictionaryWithDictionary:@{@"nodes":[NSMutableDictionary dictionary], @"host":[NSValue valueWithPointer:view]}];
            windows[windowKey] = context;
            attachFocus(window, context);
            attachFocus(view, context);
            attachHitTest(window);
            attachHitTest(view);
        }
        NSMutableDictionary *snapshot = [[state mutableCopy] autorelease];
        [snapshot removeObjectForKey:@"layout"];
        // Unchanged snapshots retain their existing native nodes and bounds; xcast_ax_frame keeps frames current.
        if ([context[@"snapshot"] isEqualToDictionary:snapshot]) return;
        context[@"snapshot"] = snapshot;
        NSMutableDictionary *nodes = context[@"nodes"];
        NSArray *roots = context[@"roots"];
        NSString *lastFocus = context[@"focus"];
        NSString *lastStatus = context[@"status"];
        NSMutableArray *children = [NSMutableArray array];
        NSMutableSet *ids = [NSMutableSet set];
        for (NSDictionary *model in state[@"nodes"]) {
            NSString *key = model[@"id"];
            [ids addObject:key];
            XCastAXNode *node = nodes[key];
            if (!node) { node = [[[XCastAXNode alloc] init] autorelease]; nodes[key] = node; }
            NSDictionary *previous = node.model;
            BOOL valueChanged = previous && ![previous[@"value"] isEqual:model[@"value"]];
            BOOL titleChanged = previous && ![previous[@"label"] isEqual:model[@"label"]];
            BOOL selectionChanged = previous && (![previous[@"selectionStart"] isEqual:model[@"selectionStart"]] || ![previous[@"selectionLength"] isEqual:model[@"selectionLength"]]);
            node.model = model;
            node.accessibilityParent = view;
            node.accessibilityRole = model[@"role"];
            node.accessibilitySubrole = [model[@"secure"] boolValue] ? NSAccessibilitySecureTextFieldSubrole : nil;
            node.accessibilityLabel = model[@"label"];
            node.accessibilityHelp = model[@"help"];
            node.accessibilityIdentifier = key;
            // Layout callbacks supply full navigation bounds and clipped hit targets.
            node.accessibilityFrame = NSZeroRect;
            node.hitFrame = NSZeroRect;
            [children addObject:node];
            if (valueChanged) NSAccessibilityPostNotification(node, NSAccessibilityValueChangedNotification);
            if (titleChanged) NSAccessibilityPostNotification(node, NSAccessibilityTitleChangedNotification);
            if (selectionChanged && [model[@"editable"] boolValue]) NSAccessibilityPostNotification(node, NSAccessibilitySelectedTextChangedNotification);
        }
        for (NSString *key in [[nodes.allKeys copy] autorelease]) if (![ids containsObject:key]) [nodes removeObjectForKey:key];
        BOOL changed = ![roots isEqualToArray:children];
        context[@"roots"] = children;
        roots = children;
        view.accessibilityElement = NO;
        view.accessibilityChildren = roots;
        if (changed) NSAccessibilityPostNotification(view, NSAccessibilityLayoutChangedNotification);
        NSString *focus = state[@"focus"];
        if (![lastFocus isEqualToString:focus]) {
            context[@"focus"] = focus;
            // VoiceOver may activate a window receiving a focus notification.
            if (nodes[focus] && window.isKeyWindow) NSAccessibilityPostNotification(nodes[focus], NSAccessibilityFocusedUIElementChangedNotification);
        }
        NSString *status = state[@"status"] ?: @"";
        if (![lastStatus isEqualToString:status]) {
            context[@"status"] = status;
            if (status.length && window.isKeyWindow)
                NSAccessibilityPostNotificationWithUserInfo(view, NSAccessibilityAnnouncementRequestedNotification,
                    @{NSAccessibilityAnnouncementKey:status, NSAccessibilityPriorityKey:@(NSAccessibilityPriorityHigh)});
        }
    }
}
char *xcast_ax_events(void) {
    if (!events || events.count == 0) return NULL;
    @autoreleasepool {
        NSData *data = [NSJSONSerialization dataWithJSONObject:events options:0 error:nil];
        char *result = strdup([[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] autorelease].UTF8String);
        [events removeAllObjects];
        return result;
    }
}
