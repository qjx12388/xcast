// Test-only observer: read the actual AppKit status button after host updates.
#import <AppKit/AppKit.h>
#import <objc/runtime.h>
#include <unistd.h>

static NSArray *menuItems(NSMenu *menu) {
    NSMutableArray *items = [NSMutableArray array];
    for (NSMenuItem *entry in menu.itemArray) {
        [items addObject:@{@"title": entry.title, @"hasImage": @((BOOL)(entry.image != nil)),
                           @"tooltip": entry.toolTip ?: @"", @"enabled": @(entry.enabled),
                           @"separator": @(entry.separatorItem), @"alternate": @(entry.alternate),
                           @"key": entry.keyEquivalent, @"modifiers": @(entry.keyEquivalentModifierMask),
                           @"items": entry.submenu ? menuItems(entry.submenu) : @[]}];
    }
    return items;
}

@interface NSStatusBar (XCastAcceptance)
- (NSStatusItem *)xcast_observedStatusItemWithLength:(CGFloat)length;
@end

@implementation NSStatusBar (XCastAcceptance)
+ (void)load {
    if (!getenv("XCAST_ACCEPTANCE_STATUS_IMAGES")) return;
    method_exchangeImplementations(
        class_getInstanceMethod(self, @selector(statusItemWithLength:)),
        class_getInstanceMethod(self, @selector(xcast_observedStatusItemWithLength:)));
}

- (NSStatusItem *)xcast_observedStatusItemWithLength:(CGFloat)length {
    NSStatusItem *item = [self xcast_observedStatusItemWithLength:length];
    __weak NSStatusItem *observed = item;
    __block NSDictionary *previous;
    NSTimer *timer = [NSTimer timerWithTimeInterval:0.05 repeats:YES block:^(NSTimer *timer) {
        NSStatusItem *current = observed;
        if (!current) { [timer invalidate]; return; }
        NSStatusBarButton *button = current.button;
        NSImage *image = button.image;
        NSDictionary *state = @{
            @"pid": @(getpid()), @"title": button.title ?: @"",
            @"hasImage": @((BOOL)(image != nil)), @"isTemplate": @(image.isTemplate),
            @"width": @(image.size.width), @"height": @(image.size.height), @"items": menuItems(current.menu)
        };
        if ([state isEqual:previous]) return;
        previous = state;
        NSData *json = [NSJSONSerialization dataWithJSONObject:state options:0 error:nil];
        NSString *path = [NSString stringWithUTF8String:getenv("XCAST_ACCEPTANCE_STATUS_IMAGES")];
        // One JSON line per observed change; only this isolated host writes it.
        NSFileHandle *output = [NSFileHandle fileHandleForWritingAtPath:path];
        [output seekToEndOfFile];
        [output writeData:json];
        [output writeData:[@"\n" dataUsingEncoding:NSUTF8StringEncoding]];
        [output closeFile];
    }];
    [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];
    return item;
}
@end
