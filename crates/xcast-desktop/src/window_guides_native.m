#import <AppKit/AppKit.h>
#import <QuartzCore/QuartzCore.h>
#include <math.h>
#include <stdbool.h>
#include <stdint.h>

typedef struct {
    double x;
    double y;
    double width;
    double height;
} XCastGuideRect;

typedef struct {
    XCastGuideRect screen;
    XCastGuideRect safe_frame;
    int32_t col;
    int32_t row;
    XCastGuideRect active_zone;
    XCastGuideRect snap_frame;
    XCastGuideRect snap_preview;
    double vertical_guides[2];
    double horizontal_guides[4];
} XCastNineZoneLayout;

typedef int32_t (*XCastComputeNineZoneFn)(
    XCastGuideRect visible,
    XCastGuideRect window,
    XCastNineZoneLayout *out);

static NSRect xcast_nsrect_from_guide(XCastGuideRect r) {
    return NSMakeRect(r.x, r.y, r.width, r.height);
}

static XCastGuideRect xcast_guide_from_nsrect(NSRect r) {
    XCastGuideRect out = {r.origin.x, r.origin.y, r.size.width, r.size.height};
    return out;
}

static CGFloat xcast_snap_stroke(CGFloat coord, CGFloat scale) {
    return (floor(coord * scale) + 0.5) / scale;
}

static BOOL xcast_is_dark_appearance(NSAppearance *appearance) {
    if (!appearance) return YES;
    NSAppearanceName match = [appearance bestMatchFromAppearancesWithNames:@[
        NSAppearanceNameDarkAqua,
        NSAppearanceNameAqua,
    ]];
    return [match isEqualToString:NSAppearanceNameDarkAqua];
}

static BOOL xcast_free_placement_modifier_down(NSEventModifierFlags flags) {
    return (flags & (NSEventModifierFlagShift | NSEventModifierFlagOption)) != 0;
}

static BOOL xcast_overlay_needs_display(
    BOOL had_layout,
    BOOL was_visible,
    XCastNineZoneLayout prev_layout,
    XCastNineZoneLayout next_layout,
    BOOL prev_free_placement,
    BOOL next_free_placement
) {
    if (!had_layout || !was_visible) {
        return YES;
    }
    if (prev_layout.col != next_layout.col || prev_layout.row != next_layout.row) {
        return YES;
    }
    if (prev_free_placement != next_free_placement) {
        return YES;
    }
    if (!NSEqualRects(xcast_nsrect_from_guide(prev_layout.safe_frame),
                      xcast_nsrect_from_guide(next_layout.safe_frame))) {
        return YES;
    }
    if (!NSEqualRects(xcast_nsrect_from_guide(prev_layout.active_zone),
                      xcast_nsrect_from_guide(next_layout.active_zone))) {
        return YES;
    }
    return NO;
}

@interface XCastNineZoneOverlayWindow : NSWindow
@end

@implementation XCastNineZoneOverlayWindow

- (instancetype)initWithContentRect:(NSRect)contentRect {
    self = [super initWithContentRect:contentRect
                            styleMask:NSWindowStyleMaskBorderless
                              backing:NSBackingStoreBuffered
                                defer:YES];
    if (self) {
        self.title = @"XCast Window Guides";
        self.opaque = NO;
        self.backgroundColor = [NSColor clearColor];
        self.hasShadow = NO;
        self.ignoresMouseEvents = YES;
        self.releasedWhenClosed = NO;
        self.animationBehavior = NSWindowAnimationBehaviorNone;
        self.collectionBehavior =
            NSWindowCollectionBehaviorCanJoinAllSpaces |
            NSWindowCollectionBehaviorStationary |
            NSWindowCollectionBehaviorTransient |
            NSWindowCollectionBehaviorIgnoresCycle;
    }
    return self;
}

- (BOOL)canBecomeKeyWindow {
    return NO;
}

- (BOOL)canBecomeMainWindow {
    return NO;
}

@end

@interface XCastNineZoneOverlayView : NSView
@property(nonatomic, assign) XCastNineZoneLayout guideLayout;
@property(nonatomic, assign) BOOL hasGuideLayout;
@property(nonatomic, assign) BOOL freePlacement;
@end

@implementation XCastNineZoneOverlayView

- (BOOL)isOpaque {
    return NO;
}

- (void)drawDualLineFrom:(NSPoint)from
                      to:(NSPoint)to
               dashPhase:(CGFloat)dashPhase
                 backing:(NSColor *)backingColor
              foreground:(NSColor *)foregroundColor {
    CGFloat dash[2] = {5.0, 4.0};

    NSBezierPath *backPath = [NSBezierPath bezierPath];
    [backPath moveToPoint:from];
    [backPath lineToPoint:to];
    backPath.lineWidth = 2.5;
    [backPath setLineDash:dash count:2 phase:dashPhase];
    [backingColor setStroke];
    [backPath stroke];

    NSBezierPath *frontPath = [NSBezierPath bezierPath];
    [frontPath moveToPoint:from];
    [frontPath lineToPoint:to];
    frontPath.lineWidth = 1.0;
    [frontPath setLineDash:dash count:2 phase:dashPhase];
    [foregroundColor setStroke];
    [frontPath stroke];
}

- (void)drawSolidDualLineFrom:(NSPoint)from
                           to:(NSPoint)to
                      backing:(NSColor *)backingColor
                   foreground:(NSColor *)foregroundColor
                 backingWidth:(CGFloat)backingWidth
              foregroundWidth:(CGFloat)foregroundWidth {
    NSBezierPath *backPath = [NSBezierPath bezierPath];
    [backPath moveToPoint:from];
    [backPath lineToPoint:to];
    backPath.lineWidth = backingWidth;
    [backingColor setStroke];
    [backPath stroke];

    NSBezierPath *frontPath = [NSBezierPath bezierPath];
    [frontPath moveToPoint:from];
    [frontPath lineToPoint:to];
    frontPath.lineWidth = foregroundWidth;
    [foregroundColor setStroke];
    [frontPath stroke];
}

- (void)drawRect:(NSRect)dirtyRect {
    [[NSColor clearColor] set];
    NSRectFill(dirtyRect);
    if (!self.hasGuideLayout) {
        return;
    }

    NSRect bounds = self.bounds;
    CGFloat scale = self.window ? self.window.backingScaleFactor : 1.0;
    if (scale < 1.0) {
        scale = 1.0;
    }
    BOOL isDark = xcast_is_dark_appearance(self.effectiveAppearance);

    NSColor *accent = [NSColor controlAccentColor];
    NSColor *backingStroke = isDark
        ? [NSColor colorWithWhite:0.0 alpha:0.22]
        : [NSColor colorWithWhite:0.0 alpha:0.12];
    NSColor *lineForeground = self.freePlacement
        ? (isDark ? [NSColor colorWithWhite:1.0 alpha:0.26]
                  : [NSColor colorWithWhite:1.0 alpha:0.48])
        : (isDark ? [NSColor colorWithWhite:1.0 alpha:0.42]
                  : [NSColor colorWithWhite:1.0 alpha:0.72]);
    NSColor *crossColor = self.freePlacement
        ? (isDark ? [NSColor colorWithWhite:1.0 alpha:0.35]
                  : [NSColor colorWithWhite:1.0 alpha:0.55])
        : (isDark ? [NSColor colorWithWhite:1.0 alpha:0.65]
                  : [NSColor colorWithWhite:1.0 alpha:0.88]);

    NSRect safe = xcast_nsrect_from_guide(self.guideLayout.safe_frame);
    if (safe.size.width < 3.0 || safe.size.height < 3.0) {
        safe = bounds;
    }

    CGFloat safeLeft = xcast_snap_stroke(safe.origin.x, scale);
    CGFloat safeRight = xcast_snap_stroke(NSMaxX(safe), scale);
    CGFloat safeBottom = xcast_snap_stroke(safe.origin.y, scale);
    CGFloat safeTop = xcast_snap_stroke(NSMaxY(safe), scale);
    CGFloat safeMidX = xcast_snap_stroke(NSMidX(safe), scale);
    CGFloat safeMidY = xcast_snap_stroke(NSMidY(safe), scale);

    CGFloat vx0 = xcast_snap_stroke(self.guideLayout.vertical_guides[0], scale);
    CGFloat vx1 = xcast_snap_stroke(self.guideLayout.vertical_guides[1], scale);
    CGFloat hy[4] = {
        xcast_snap_stroke(self.guideLayout.horizontal_guides[0], scale),
        xcast_snap_stroke(self.guideLayout.horizontal_guides[1], scale),
        xcast_snap_stroke(self.guideLayout.horizontal_guides[2], scale),
        xcast_snap_stroke(self.guideLayout.horizontal_guides[3], scale),
    };

    // Safe-area outer dashed boundary.
    [self drawDualLineFrom:NSMakePoint(safeLeft, safeBottom)
                        to:NSMakePoint(safeLeft, safeTop)
                 dashPhase:0.0
                   backing:backingStroke
                foreground:lineForeground];
    [self drawDualLineFrom:NSMakePoint(safeRight, safeBottom)
                        to:NSMakePoint(safeRight, safeTop)
                 dashPhase:0.0
                   backing:backingStroke
                foreground:lineForeground];
    [self drawDualLineFrom:NSMakePoint(safeLeft, safeBottom)
                        to:NSMakePoint(safeRight, safeBottom)
                 dashPhase:0.0
                   backing:backingStroke
                foreground:lineForeground];
    [self drawDualLineFrom:NSMakePoint(safeLeft, safeTop)
                        to:NSMakePoint(safeRight, safeTop)
                 dashPhase:0.0
                   backing:backingStroke
                foreground:lineForeground];

    // Inner 3×5 dashed guide lines inside the safe area.
    [self drawDualLineFrom:NSMakePoint(vx0, safeBottom)
                        to:NSMakePoint(vx0, safeTop)
                 dashPhase:0.0
                   backing:backingStroke
                foreground:lineForeground];
    [self drawDualLineFrom:NSMakePoint(vx1, safeBottom)
                        to:NSMakePoint(vx1, safeTop)
                 dashPhase:0.0
                   backing:backingStroke
                foreground:lineForeground];
    for (int yi = 0; yi < 4; yi++) {
        [self drawDualLineFrom:NSMakePoint(safeLeft, hy[yi])
                            to:NSMakePoint(safeRight, hy[yi])
                     dashPhase:0.0
                       backing:backingStroke
                    foreground:lineForeground];
    }

    // Subtle 8 pt "+" marks at the 8 inner grid intersections.
    CGFloat xs[2] = {vx0, vx1};
    for (int xi = 0; xi < 2; xi++) {
        for (int yi = 0; yi < 4; yi++) {
            NSBezierPath *backCross = [NSBezierPath bezierPath];
            [backCross moveToPoint:NSMakePoint(xs[xi] - 4.0, hy[yi])];
            [backCross lineToPoint:NSMakePoint(xs[xi] + 4.0, hy[yi])];
            [backCross moveToPoint:NSMakePoint(xs[xi], hy[yi] - 4.0)];
            [backCross lineToPoint:NSMakePoint(xs[xi], hy[yi] + 4.0)];
            backCross.lineWidth = 2.5;
            [backingStroke setStroke];
            [backCross stroke];

            NSBezierPath *frontCross = [NSBezierPath bezierPath];
            [frontCross moveToPoint:NSMakePoint(xs[xi] - 4.0, hy[yi])];
            [frontCross lineToPoint:NSMakePoint(xs[xi] + 4.0, hy[yi])];
            [frontCross moveToPoint:NSMakePoint(xs[xi], hy[yi] - 4.0)];
            [frontCross lineToPoint:NSMakePoint(xs[xi], hy[yi] + 4.0)];
            frontCross.lineWidth = 1.0;
            [crossColor setStroke];
            [frontCross stroke];
        }
    }

    // Minimal Raycast-style active zone hairline and alignment lines (no fill or preview box).
    if (!self.freePlacement) {
        NSRect active = xcast_nsrect_from_guide(self.guideLayout.active_zone);
        CGFloat ax0 = xcast_snap_stroke(active.origin.x, scale);
        CGFloat ax1 = xcast_snap_stroke(NSMaxX(active), scale);
        CGFloat ay0 = xcast_snap_stroke(active.origin.y, scale);
        CGFloat ay1 = xcast_snap_stroke(NSMaxY(active), scale);

        if (ax1 > ax0 && ay1 > ay0) {
            NSBezierPath *framePath =
                [NSBezierPath bezierPathWithRect:NSMakeRect(ax0, ay0, ax1 - ax0, ay1 - ay0)];
            framePath.lineWidth = 1.0;
            [[NSColor colorWithWhite:(isDark ? 1.0 : 0.0) alpha:0.28] setStroke];
            [framePath stroke];
        }

        NSColor *anchorBacking = [NSColor colorWithWhite:0.0 alpha:0.32];
        NSColor *anchorForeground = [accent colorWithAlphaComponent:0.92];

        if (self.guideLayout.col == 0) {
            [self drawSolidDualLineFrom:NSMakePoint(safeLeft, ay0)
                                     to:NSMakePoint(safeLeft, ay1)
                                backing:anchorBacking
                             foreground:anchorForeground
                           backingWidth:3.0
                        foregroundWidth:1.5];
        } else if (self.guideLayout.col == 2) {
            [self drawSolidDualLineFrom:NSMakePoint(safeRight, ay0)
                                     to:NSMakePoint(safeRight, ay1)
                                backing:anchorBacking
                             foreground:anchorForeground
                           backingWidth:3.0
                        foregroundWidth:1.5];
        } else {
            [self drawSolidDualLineFrom:NSMakePoint(safeMidX, safeBottom)
                                     to:NSMakePoint(safeMidX, safeTop)
                                backing:anchorBacking
                             foreground:anchorForeground
                           backingWidth:3.0
                        foregroundWidth:1.5];
        }

        if (self.guideLayout.row == 0) {
            [self drawSolidDualLineFrom:NSMakePoint(ax0, safeTop)
                                     to:NSMakePoint(ax1, safeTop)
                                backing:anchorBacking
                             foreground:anchorForeground
                           backingWidth:3.0
                        foregroundWidth:1.5];
        } else if (self.guideLayout.row == 4) {
            [self drawSolidDualLineFrom:NSMakePoint(ax0, safeBottom)
                                     to:NSMakePoint(ax1, safeBottom)
                                backing:anchorBacking
                             foreground:anchorForeground
                           backingWidth:3.0
                        foregroundWidth:1.5];
        } else if (self.guideLayout.row == 2) {
            [self drawSolidDualLineFrom:NSMakePoint(safeLeft, safeMidY)
                                     to:NSMakePoint(safeRight, safeMidY)
                                backing:anchorBacking
                             foreground:anchorForeground
                           backingWidth:3.0
                        foregroundWidth:1.5];
        } else {
            CGFloat rowMidY = xcast_snap_stroke(NSMidY(active), scale);
            [self drawSolidDualLineFrom:NSMakePoint(safeLeft, rowMidY)
                                     to:NSMakePoint(safeRight, rowMidY)
                                backing:anchorBacking
                             foreground:anchorForeground
                           backingWidth:3.0
                        foregroundWidth:1.5];
        }
    }
}

@end

@interface XCastWindowGuidesController : NSObject
@property(nonatomic, weak) NSWindow *mainWindow;
@property(nonatomic, assign) XCastComputeNineZoneFn computeFn;
@property(nonatomic, strong) XCastNineZoneOverlayWindow *overlayWindow;
@property(nonatomic, strong) XCastNineZoneOverlayView *overlayView;
@property(nonatomic, assign) BOOL dragging;
@property(nonatomic, assign) int32_t suppressDepth;
@property(nonatomic, assign) NSRect lastKnownFrame;
@property(nonatomic, strong) NSTimer *dragPollTimer;
@property(nonatomic, strong) id localMouseUpMonitor;
@property(nonatomic, strong) id localFlagsMonitor;
@property(nonatomic, assign) uint64_t fadeGeneration;
@property(nonatomic, assign) XCastNineZoneLayout currentLayout;
@property(nonatomic, assign) BOOL hasCurrentLayout;
@property(nonatomic, assign) BOOL overlayVisible;
@property(nonatomic, assign) BOOL tornDown;
@end

static XCastWindowGuidesController *gController = nil;

@implementation XCastWindowGuidesController

- (instancetype)initWithMainWindow:(NSWindow *)window
                         computeFn:(XCastComputeNineZoneFn)computeFn {
    self = [super init];
    if (self) {
        _mainWindow = window;
        _computeFn = computeFn;
        _lastKnownFrame = window.frame;

        NSNotificationCenter *center = [NSNotificationCenter defaultCenter];
        [center addObserver:self
                   selector:@selector(handleWindowDidMove:)
                       name:NSWindowDidMoveNotification
                     object:window];
        [center addObserver:self
                   selector:@selector(handleWindowDidResize:)
                       name:NSWindowDidResizeNotification
                     object:window];
        [center addObserver:self
                   selector:@selector(handleCancelNotification:)
                       name:NSWindowDidResignKeyNotification
                     object:window];
        [center addObserver:self
                   selector:@selector(handleCancelNotification:)
                       name:NSWindowWillMiniaturizeNotification
                     object:window];
        [center addObserver:self
                   selector:@selector(handleWindowWillClose:)
                       name:NSWindowWillCloseNotification
                     object:window];
        [center addObserver:self
                   selector:@selector(handleCancelNotification:)
                       name:NSApplicationDidResignActiveNotification
                     object:NSApp];
    }
    return self;
}

- (void)dealloc {
    [self teardown];
}

- (void)ensureOverlay {
    if (self.overlayWindow && self.overlayView) {
        return;
    }
    NSRect initial = self.mainWindow.screen ? self.mainWindow.screen.visibleFrame
                                            : NSMakeRect(0, 0, 100, 100);
    self.overlayWindow = [[XCastNineZoneOverlayWindow alloc] initWithContentRect:initial];
    self.overlayView = [[XCastNineZoneOverlayView alloc] initWithFrame:self.overlayWindow.contentView.bounds];
    self.overlayView.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [self.overlayWindow.contentView addSubview:self.overlayView];
}

- (NSScreen *)screenForWindowFrame:(NSRect)frame mainWindow:(NSWindow *)window {
    NSPoint center = NSMakePoint(NSMidX(frame), NSMidY(frame));
    for (NSScreen *screen in [NSScreen screens]) {
        if (NSPointInRect(center, screen.frame)) {
            return screen;
        }
    }
    return window.screen ?: [NSScreen mainScreen];
}

- (void)stopDragTracking {
    if (self.dragPollTimer) {
        [self.dragPollTimer invalidate];
        self.dragPollTimer = nil;
    }
    if (self.localMouseUpMonitor) {
        [NSEvent removeMonitor:self.localMouseUpMonitor];
        self.localMouseUpMonitor = nil;
    }
    if (self.localFlagsMonitor) {
        [NSEvent removeMonitor:self.localFlagsMonitor];
        self.localFlagsMonitor = nil;
    }
}

- (void)hideOverlayAnimated:(BOOL)animated {
    self.overlayVisible = NO;
    self.fadeGeneration += 1;
    uint64_t generation = self.fadeGeneration;
    XCastNineZoneOverlayWindow *overlay = self.overlayWindow;
    if (!overlay || !overlay.isVisible) {
        return;
    }
    if (!animated) {
        overlay.alphaValue = 0.0;
        [overlay orderOut:nil];
        return;
    }
    __weak XCastWindowGuidesController *weakSelf = self;
    [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
        context.duration = 0.10;
        overlay.animator.alphaValue = 0.0;
    } completionHandler:^{
        XCastWindowGuidesController *strongSelf = weakSelf;
        if (!strongSelf || strongSelf.fadeGeneration != generation || strongSelf.dragging) {
            return;
        }
        [strongSelf.overlayWindow orderOut:nil];
    }];
}

- (void)updateOverlayForWindow:(NSWindow *)window {
    if (!window || !window.isVisible || !self.computeFn) {
        return;
    }
    NSRect frame = window.frame;
    NSScreen *screen = [self screenForWindowFrame:frame mainWindow:window];
    if (!screen) {
        return;
    }

    XCastNineZoneLayout layout;
    if (!self.computeFn(xcast_guide_from_nsrect(screen.visibleFrame),
                        xcast_guide_from_nsrect(frame),
                        &layout)) {
        return;
    }

    [self ensureOverlay];
    BOOL wasVisible = self.overlayWindow.isVisible;
    BOOL frameChanged = !NSEqualRects(self.overlayWindow.frame, screen.visibleFrame);
    BOOL levelChanged = self.overlayWindow.level != window.level;
    BOOL freePlacement = xcast_free_placement_modifier_down([NSEvent modifierFlags]);
    BOOL needsDisplay = xcast_overlay_needs_display(
        self.hasCurrentLayout,
        wasVisible,
        self.currentLayout,
        layout,
        self.overlayView.freePlacement,
        freePlacement
    );
    self.currentLayout = layout;
    self.hasCurrentLayout = YES;

    if (frameChanged) {
        [self.overlayWindow setFrame:screen.visibleFrame display:NO];
    }
    if (levelChanged) {
        self.overlayWindow.level = window.level;
    }
    if (needsDisplay || frameChanged) {
        self.overlayView.guideLayout = layout;
        self.overlayView.hasGuideLayout = YES;
        self.overlayView.freePlacement = freePlacement;
        [self.overlayView setNeedsDisplay:YES];
    }

    BOOL needsFadeIn = !wasVisible || !self.overlayVisible;
    if (!wasVisible) {
        self.overlayWindow.alphaValue = 0.0;
    }
    if (needsFadeIn || frameChanged || levelChanged) {
        [self.overlayWindow orderWindow:NSWindowBelow relativeTo:window.windowNumber];
    }
    if (needsFadeIn) {
        self.overlayVisible = YES;
        self.fadeGeneration += 1;
        XCastNineZoneOverlayWindow *overlay = self.overlayWindow;
        [NSAnimationContext runAnimationGroup:^(NSAnimationContext *context) {
            context.duration = 0.08;
            overlay.animator.alphaValue = 1.0;
        } completionHandler:nil];
    }
}

- (void)beginDragForWindow:(NSWindow *)window {
    self.dragging = YES;
    [self stopDragTracking];

    __weak XCastWindowGuidesController *weakSelf = self;
    self.localMouseUpMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskLeftMouseUp
                                                                     handler:^NSEvent *(NSEvent *event) {
        XCastWindowGuidesController *strongSelf = weakSelf;
        if (strongSelf && strongSelf.dragging) {
            if (strongSelf.overlayView) {
                strongSelf.overlayView.freePlacement =
                    xcast_free_placement_modifier_down(event.modifierFlags);
            }
            [strongSelf finishDragWithSnap:YES];
        }
        return event;
    }];

    self.localFlagsMonitor = [NSEvent addLocalMonitorForEventsMatchingMask:NSEventMaskFlagsChanged
                                                                   handler:^NSEvent *(NSEvent *event) {
        XCastWindowGuidesController *strongSelf = weakSelf;
        if (strongSelf && strongSelf.dragging) {
            if (([NSEvent pressedMouseButtons] & 1) == 0) {
                [strongSelf finishDragWithSnap:YES];
                return event;
            }
            if (strongSelf.overlayView) {
                strongSelf.overlayView.freePlacement =
                    xcast_free_placement_modifier_down(event.modifierFlags);
                [strongSelf.overlayView setNeedsDisplay:YES];
            }
        }
        return event;
    }];

    NSTimer *timer = [NSTimer timerWithTimeInterval:0.03
                                            repeats:YES
                                              block:^(NSTimer *t) {
        (void)t;
        XCastWindowGuidesController *strongSelf = weakSelf;
        if (!strongSelf || !strongSelf.dragging) {
            return;
        }
        NSWindow *mainWin = strongSelf.mainWindow;
        if (!mainWin || !mainWin.isVisible || !mainWin.isKeyWindow || NSApp.isHidden) {
            [strongSelf finishDragWithSnap:NO];
            return;
        }
        if (([NSEvent pressedMouseButtons] & 1) == 0) {
            [strongSelf finishDragWithSnap:YES];
            return;
        }
        BOOL freeNow = xcast_free_placement_modifier_down([NSEvent modifierFlags]);
        if (strongSelf.overlayView && strongSelf.overlayView.freePlacement != freeNow) {
            strongSelf.overlayView.freePlacement = freeNow;
            [strongSelf.overlayView setNeedsDisplay:YES];
        }
    }];
    self.dragPollTimer = timer;
    // Schedule in common modes so the timer runs during AppKit's window-drag tracking loop.
    [[NSRunLoop mainRunLoop] addTimer:timer forMode:NSRunLoopCommonModes];

    [self updateOverlayForWindow:window];
}

- (void)finishDragWithSnap:(BOOL)shouldSnap {
    BOOL wasDragging = self.dragging;
    self.dragging = NO;
    [self stopDragTracking];

    NSWindow *window = self.mainWindow;
    BOOL wasFreePlacement = self.overlayView ? self.overlayView.freePlacement : NO;
    BOOL freePlacement =
        xcast_free_placement_modifier_down([NSEvent modifierFlags]) || wasFreePlacement;
    [self hideOverlayAnimated:shouldSnap];

    if (!wasDragging || !shouldSnap || freePlacement || !window || !window.isVisible ||
        !window.isKeyWindow || !self.computeFn) {
        return;
    }

    __weak XCastWindowGuidesController *weakSelf = self;
    dispatch_async(dispatch_get_main_queue(), ^{
        XCastWindowGuidesController *strongSelf = weakSelf;
        NSWindow *targetWindow = strongSelf.mainWindow;
        if (!strongSelf || strongSelf.dragging || strongSelf.suppressDepth > 0 ||
            !targetWindow || !targetWindow.isVisible || !targetWindow.isKeyWindow) {
            return;
        }
        if (xcast_free_placement_modifier_down([NSEvent modifierFlags])) {
            return;
        }
        NSRect currentFrame = targetWindow.frame;
        NSScreen *screen = [strongSelf screenForWindowFrame:currentFrame mainWindow:targetWindow];
        if (!screen) {
            return;
        }
        XCastNineZoneLayout layout;
        if (!strongSelf.computeFn(xcast_guide_from_nsrect(screen.visibleFrame),
                                  xcast_guide_from_nsrect(currentFrame),
                                  &layout)) {
            return;
        }
        NSRect snapRect = xcast_nsrect_from_guide(layout.snap_frame);
        if (fabs(snapRect.origin.x - currentFrame.origin.x) < 1.0 &&
            fabs(snapRect.origin.y - currentFrame.origin.y) < 1.0) {
            strongSelf.lastKnownFrame = currentFrame;
            return;
        }
        strongSelf.suppressDepth += 1;
        [targetWindow setFrame:snapRect display:YES animate:YES];
        strongSelf.lastKnownFrame = targetWindow.frame;
        strongSelf.suppressDepth -= 1;
    });
}

- (void)handleWindowDidMove:(NSNotification *)notification {
    (void)notification;
    NSWindow *window = self.mainWindow;
    if (!window) {
        return;
    }
    NSRect frame = window.frame;
    NSRect prev = self.lastKnownFrame;
    self.lastKnownFrame = frame;

    if (self.suppressDepth > 0 || !window.isVisible || !window.isKeyWindow || window.inLiveResize) {
        return;
    }

    if (!self.dragging) {
        BOOL sizeChanged = fabs(frame.size.width - prev.size.width) >= 0.5 ||
                           fabs(frame.size.height - prev.size.height) >= 0.5;
        BOOL leftButtonDown = ([NSEvent pressedMouseButtons] & 1) != 0;
        BOOL originMoved = fabs(frame.origin.x - prev.origin.x) >= 1.0 ||
                           fabs(frame.origin.y - prev.origin.y) >= 1.0;
        if (sizeChanged || !leftButtonDown || !originMoved) {
            return;
        }
        [self beginDragForWindow:window];
        return;
    }

    [self updateOverlayForWindow:window];
}

- (void)handleWindowDidResize:(NSNotification *)notification {
    (void)notification;
    NSWindow *window = self.mainWindow;
    if (window) {
        self.lastKnownFrame = window.frame;
    }
}

- (void)handleCancelNotification:(NSNotification *)notification {
    (void)notification;
    [self finishDragWithSnap:NO];
}

- (void)handleWindowWillClose:(NSNotification *)notification {
    (void)notification;
    [self teardown];
    if (gController == self) {
        gController = nil;
    }
}

- (void)teardown {
    if (self.tornDown) {
        return;
    }
    self.tornDown = YES;
    self.dragging = NO;
    self.overlayVisible = NO;
    [self stopDragTracking];
    [[NSNotificationCenter defaultCenter] removeObserver:self];
    if (self.overlayWindow) {
        [self.overlayWindow orderOut:nil];
        [self.overlayWindow close];
        self.overlayWindow = nil;
    }
    self.overlayView = nil;
}

@end

void xcast_window_guides_install(void *main_window, XCastComputeNineZoneFn compute_fn) {
    if (![NSThread isMainThread] || !main_window || !compute_fn) {
        return;
    }
    NSWindow *window = (__bridge NSWindow *)main_window;
    if (gController && gController.mainWindow == window) {
        gController.computeFn = compute_fn;
        return;
    }
    if (gController) {
        [gController teardown];
        gController = nil;
    }
    gController = [[XCastWindowGuidesController alloc] initWithMainWindow:window
                                                                computeFn:compute_fn];
}

void xcast_window_guides_set_suppressed(bool suppressed) {
    if (![NSThread isMainThread] || !gController) {
        return;
    }
    if (suppressed) {
        gController.suppressDepth += 1;
    } else if (gController.suppressDepth > 0) {
        gController.suppressDepth -= 1;
        NSWindow *window = gController.mainWindow;
        if (window && gController.suppressDepth == 0) {
            gController.lastKnownFrame = window.frame;
        }
    }
}

void xcast_window_guides_hide(void) {
    if (![NSThread isMainThread] || !gController) {
        return;
    }
    [gController finishDragWithSnap:NO];
}

void xcast_window_guides_start_drag(void *main_window) {
    if (![NSThread isMainThread] || !main_window) {
        return;
    }
    NSWindow *window = (__bridge NSWindow *)main_window;
    NSEvent *event = [NSApp currentEvent];
    if (!event || event.type != NSEventTypeLeftMouseDown || event.window != window) {
        return;
    }
    __weak NSWindow *weakWindow = window;
    // Defer out of GPUI's handle_view_event so performWindowDragWithEvent: is never re-entrant.
    dispatch_async(dispatch_get_main_queue(), ^{
        NSWindow *target = weakWindow;
        if (!target || !target.isVisible || !target.isKeyWindow) {
            return;
        }
        if (([NSEvent pressedMouseButtons] & 1) == 0) {
            return;
        }
        [target performWindowDragWithEvent:event];
        if (gController && gController.mainWindow == target && gController.dragging) {
            [gController finishDragWithSnap:YES];
        }
    });
}
