// Native AX publication contract. Builds a hidden fixture window; no event loop.
#import <AppKit/AppKit.h>
#import <assert.h>
#include "../../crates/xcast-desktop/src/accessibility.m"

static NSString *const title = @"Fixture/Frame Test";

static NSDictionary *makeState(NSArray *nodes, BOOL layout) {
    return @{@"window": title, @"nodes": nodes, @"focus": @"entry:0",
             @"status": @"", @"layout": @(layout)};
}

static NSDictionary *item(NSString *identifier, NSString *label, NSString *scene) {
    return @{@"id": identifier, @"role": @"AXButton", @"label": label,
             @"value": @"", @"scene": scene, @"press": @YES};
}

static void update(NSDictionary *state) {
    NSError *error = nil;
    NSData *data = [NSJSONSerialization dataWithJSONObject:state options:0 error:&error];
    assert(data && !error);
    NSString *json = [[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] autorelease];
    xcast_ax_update(json.UTF8String);
}

static XCastAXNode *findNode(NSString *identifier) {
    NSWindow *window = nil;
    for (NSWindow *candidate in NSApp.windows) {
        if ([candidate.title isEqualToString:title]) { window = candidate; break; }
    }
    for (XCastAXNode *node in window.contentView.accessibilityChildren) {
        if ([node.accessibilityIdentifier isEqualToString:identifier]) return node;
    }
    return nil;
}

static void setFrame(NSString *identifier) {
    xcast_ax_frame(title.UTF8String, identifier.UTF8String, 20, 30, 100, 40, 25, 35, 80, 30);
}

static void assertCleared(XCastAXNode *node) {
    assert(node);
    assert(NSEqualRects(node.accessibilityFrame, NSZeroRect));
    assert(NSEqualRects(node.hitFrame, NSZeroRect));
}

int main(void) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSWindow *window = [[NSWindow alloc] initWithContentRect:NSMakeRect(20, 20, 500, 300)
            styleMask:NSWindowStyleMaskTitled backing:NSBackingStoreBuffered defer:NO];
        window.title = title;
        NSArray *initial = @[item(@"entry:0", @"First", @"s1"), item(@"entry:1", @"Second", @"s1")];
        update(makeState(initial, YES));
        XCastAXNode *first = findNode(@"entry:0");
        XCastAXNode *second = findNode(@"entry:1");
        assert(first && second);
        setFrame(@"entry:0"); setFrame(@"entry:1");
        NSRect frame = first.accessibilityFrame, hit = first.hitFrame;
        assert(!NSEqualRects(frame, NSZeroRect) && !NSEqualRects(hit, NSZeroRect));
        update(makeState(initial, NO));
        assert(NSEqualRects(findNode(@"entry:0").accessibilityFrame, frame));
        assert(NSEqualRects(findNode(@"entry:0").hitFrame, hit));
        assert(!NSEqualRects(findNode(@"entry:1").accessibilityFrame, NSZeroRect));

        NSArray *renamed = @[item(@"entry:0", @"Renamed", @"s1"), item(@"entry:1", @"Second", @"s1")];
        update(makeState(renamed, NO));
        assertCleared(findNode(@"entry:0")); assertCleared(findNode(@"entry:1"));
        setFrame(@"entry:0"); setFrame(@"entry:1");
        NSArray *newScene = @[item(@"entry:0", @"Renamed", @"s2"), item(@"entry:1", @"Second", @"s2")];
        update(makeState(newScene, NO));
        assertCleared(findNode(@"entry:0")); assertCleared(findNode(@"entry:1"));
        setFrame(@"entry:0"); setFrame(@"entry:1");
        update(makeState(@[newScene[1], newScene[0]], NO));
        assertCleared(findNode(@"entry:0")); assertCleared(findNode(@"entry:1"));
        setFrame(@"entry:0"); setFrame(@"entry:1");
        update(makeState(@[newScene[0]], NO));
        assertCleared(findNode(@"entry:0")); assert(!findNode(@"entry:1"));

        setFrame(@"entry:0");
        assert(!NSEqualRects(findNode(@"entry:0").accessibilityFrame, NSZeroRect));
        update(makeState(@[newScene[0]], YES));
        assertCleared(findNode(@"entry:0"));
        setFrame(@"entry:0");
        assert(!NSEqualRects(findNode(@"entry:0").accessibilityFrame, NSZeroRect));
        assert(!NSEqualRects(findNode(@"entry:0").hitFrame, NSZeroRect));
        // A visible window must retain its last complete render until the next render.
        [window orderFront:nil];
        assert(window.isVisible && !window.isMiniaturized);
        frame = findNode(@"entry:0").accessibilityFrame;
        hit = findNode(@"entry:0").hitFrame;
        update(makeState(initial, NO));
        assert([findNode(@"entry:0").accessibilityLabel isEqualToString:@"Renamed"]);
        assert([findNode(@"entry:0").model[@"scene"] isEqualToString:@"s2"]);
        assert(!findNode(@"entry:1"));
        assert(NSEqualRects(findNode(@"entry:0").accessibilityFrame, frame));
        assert(NSEqualRects(findNode(@"entry:0").hitFrame, hit));
        update(makeState(initial, YES));
        assert([findNode(@"entry:0").accessibilityLabel isEqualToString:@"First"]);
        assert([findNode(@"entry:0").model[@"scene"] isEqualToString:@"s1"]);
        assert(findNode(@"entry:1"));
        assertCleared(findNode(@"entry:0"));
        setFrame(@"entry:0");
        assert(!NSEqualRects(findNode(@"entry:0").accessibilityFrame, NSZeroRect));
        [window orderOut:nil];
        [window release];
        puts("PASS accessibility publication");
    }
    return 0;
}
