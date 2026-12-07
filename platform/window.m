// The platform boundary: one system WebKit surface, window events and the folder picker.
#import <AppKit/AppKit.h>
#import <WebKit/WebKit.h>

extern void app_event(const char *, const char *, const char *, int, int);
extern void app_drain(void);
extern bool app_may_quit(void);
extern void app_shutdown(void);

@interface WindowHost : NSObject <NSApplicationDelegate, NSWindowDelegate, WKScriptMessageHandler, WKNavigationDelegate>
@property NSWindow *window;
@property WKWebView *view;
@property BOOL quitting;
@property BOOL choosing;
@end
static WindowHost *host;
static void event(NSString *action, NSString *key, NSString *data, int cols, int rows) {
    app_event(action.UTF8String, key.UTF8String ?: "", data.UTF8String ?: "", cols, rows);
}
void ui_eval(const char *source) {
    [host.view evaluateJavaScript:[NSString stringWithUTF8String:source] completionHandler:nil];
}
void ui_wake(void) {
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 8 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{app_drain();});
}
void ui_quit(void) {
    dispatch_async(dispatch_get_main_queue(), ^{host.quitting = YES; [NSApp terminate:nil];});
}
void ui_remember(const char *folder) {
    [NSUserDefaults.standardUserDefaults setObject:[NSString stringWithUTF8String:folder] forKey:@"LastProjectDirectory"];
}
void ui_choose_folder(const char *folder) {
    if (host.choosing) return;
    host.choosing = YES;
    NSOpenPanel *panel = NSOpenPanel.openPanel;
    panel.canChooseDirectories = YES; panel.canChooseFiles = NO;
    panel.prompt = @"Start session";
    if (*folder) panel.directoryURL = [NSURL fileURLWithPath:[NSString stringWithUTF8String:folder]];
    [panel beginSheetModalForWindow:host.window completionHandler:^(NSModalResponse result) {
        host.choosing = NO;
        if (result == NSModalResponseOK) event(@"folder", nil, panel.URL.path, 0, 0);
    }];
}
@implementation WindowHost
- (void)userContentController:(WKUserContentController *)controller didReceiveScriptMessage:(WKScriptMessage *)message {
    if (!message.frameInfo.mainFrame || ![message.body isKindOfClass:NSString.class]) return;
    NSData *encoded = [message.body dataUsingEncoding:NSUTF8StringEncoding];
    id payload = [NSJSONSerialization JSONObjectWithData:encoded options:0 error:nil];
    if (![payload isKindOfClass:NSDictionary.class] || ![payload[@"action"] isKindOfClass:NSString.class]) return;
    NSString *action = payload[@"action"];
    // Folder and lifecycle callbacks are host-only.
    if ([action isEqual:@"folder"] || [action isEqual:@"activate"]) return;
    NSString *data = [payload[@"data"] isKindOfClass:NSString.class] ? payload[@"data"] : @"";
    if ([action isEqual:@"ready"]) data = [NSUserDefaults.standardUserDefaults stringForKey:@"LastProjectDirectory"] ?: @"";
    // Preserve embedded NUL when pasting terminal input.
    if ([action isEqual:@"input"]) {
        extern void app_input(int, const void *, size_t);
        NSData *bytes = [data dataUsingEncoding:NSUTF8StringEncoding];
        app_input([payload[@"id"] intValue], bytes.bytes, bytes.length);
        return;
    }
    event(action, [payload[@"id"] description], data, [payload[@"cols"] intValue], [payload[@"rows"] intValue]);
}
- (void)webView:(WKWebView *)webView decidePolicyForNavigationAction:(WKNavigationAction *)action decisionHandler:(void (^)(WKNavigationActionPolicy))handler {
    NSURL *index = [NSBundle.mainBundle.resourceURL URLByAppendingPathComponent:@"ui/index.html"];
    BOOL allowed = action.targetFrame.mainFrame && [action.request.URL.path isEqual:index.path] && action.request.URL.isFileURL;
    handler(allowed ? WKNavigationActionPolicyAllow : WKNavigationActionPolicyCancel);
}
- (void)webViewWebContentProcessDidTerminate:(WKWebView *)view { [view reload]; }
- (void)menuAction:(NSMenuItem *)item { event(item.representedObject, nil, nil, 0, 0); }
- (void)applicationDidFinishLaunching:(NSNotification *)note {
    NSMenu *bar = NSMenu.new;
    for (NSString *title in @[@"Codex Tabs", @"File", @"Edit", @"Window"]) {
        NSMenuItem *root = NSMenuItem.new;
        [bar addItem:root];
        NSMenu *menu = [[NSMenu alloc] initWithTitle:title]; root.submenu = menu;
        if ([title isEqual:@"Codex Tabs"]) [menu addItemWithTitle:@"Quit Codex Tabs" action:@selector(terminate:) keyEquivalent:@"q"];
        if ([title isEqual:@"File"] || [title isEqual:@"Window"]) {
            NSArray *items = [title isEqual:@"File"] ? @[@[@"New session",@"t",@"new"], @[@"Open project…",@"o",@"project"], @[@"Browse history",@"r",@"history"], @[@"Close session",@"w",@"close"]] : @[@[@"Previous tab",@"{",@"previous"], @[@"Next tab",@"}",@"next"]];
            for (NSArray *spec in items) {
                NSMenuItem *item = [menu addItemWithTitle:spec[0] action:@selector(menuAction:) keyEquivalent:spec[1]];
                item.target = self; item.representedObject = spec[2];
            }
        }
        if ([title isEqual:@"Edit"]) {
            [menu addItemWithTitle:@"Copy" action:@selector(copy:) keyEquivalent:@"c"];
            [menu addItemWithTitle:@"Paste" action:@selector(paste:) keyEquivalent:@"v"];
            [menu addItemWithTitle:@"Select All" action:@selector(selectAll:) keyEquivalent:@"a"];
        }
    }
    NSApp.mainMenu = bar;
    self.window = [[NSWindow alloc] initWithContentRect:NSMakeRect(0,0,1080,670) styleMask:(NSWindowStyleMaskTitled|NSWindowStyleMaskClosable|NSWindowStyleMaskMiniaturizable|NSWindowStyleMaskResizable) backing:NSBackingStoreBuffered defer:NO];
    self.window.title = @"Codex Tabs"; self.window.delegate = self;
    self.window.tabbingMode = NSWindowTabbingModeDisallowed;
    self.window.contentMinSize = NSMakeSize(680,410);
    WKWebViewConfiguration *config = WKWebViewConfiguration.new;
    config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
    [config.userContentController addScriptMessageHandler:self name:@"host"];
    self.view = [[WKWebView alloc] initWithFrame:self.window.contentView.bounds configuration:config];
    self.view.navigationDelegate = self; self.window.contentView = self.view;
    NSURL *ui = [NSBundle.mainBundle.resourceURL URLByAppendingPathComponent:@"ui" isDirectory:YES];
    [self.view loadFileURL:[ui URLByAppendingPathComponent:@"index.html"] allowingReadAccessToURL:ui];
    [self.window center]; [self.window makeKeyAndOrderFront:nil]; [NSApp activateIgnoringOtherApps:YES];
}
- (void)applicationDidBecomeActive:(NSNotification *)note { event(@"activate",nil,nil,0,0); }
- (BOOL)windowShouldClose:(NSWindow *)window { [NSApp terminate:nil]; return NO; }
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)app {
    return self.quitting || app_may_quit() ? NSTerminateNow : NSTerminateCancel;
}
- (void)applicationWillTerminate:(NSNotification *)note { app_shutdown(); }
@end
void ui_run(void) {
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        [app setActivationPolicy:NSApplicationActivationPolicyRegular];
        host = WindowHost.new; app.delegate = host; [app run];
    }
}
