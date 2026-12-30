// Load a page in WebKit, without a window, run a script in it and print
// the text the script gives: webkit PAGE.html SCRIPT.js [ACTIONS].
// The script is the body of an async function with the parameter `text`,
// the actions. Built and used by tests/browser.rs on macOS.
#import <Cocoa/Cocoa.h>
#import <WebKit/WebKit.h>

static void stop(NSString *why) {
    fprintf(stderr, "%s\n", why.UTF8String);
    exit(1);
}

static NSString *text(const char *path) {
    NSError *e = nil;
    NSString *s = [NSString stringWithContentsOfFile:@(path) encoding:NSUTF8StringEncoding error:&e];
    if (s == nil) stop(e.localizedDescription);
    return s;
}

@interface Driver : NSObject <WKNavigationDelegate>
@property(strong) NSString *script;
@property(strong) NSString *actions;
@end

@implementation Driver
- (void)webView:(WKWebView *)view didFinishNavigation:(WKNavigation *)nav {
    [view callAsyncJavaScript:self.script
                    arguments:@{@"text" : self.actions}
                      inFrame:nil
               inContentWorld:WKContentWorld.pageWorld
            completionHandler:^(id result, NSError *e) {
              if (e != nil) stop(e.description);
              printf("%s", [result description].UTF8String);
              exit(0);
            }];
}
- (void)webView:(WKWebView *)view didFailNavigation:(WKNavigation *)nav withError:(NSError *)e {
    stop(e.description);
}
- (void)webView:(WKWebView *)view didFailProvisionalNavigation:(WKNavigation *)nav withError:(NSError *)e {
    stop(e.description);
}
@end

int main(int argc, char **argv) {
    if (argc < 3) return 2;
    @autoreleasepool {
        NSApplication *app = NSApplication.sharedApplication;
        app.activationPolicy = NSApplicationActivationPolicyProhibited;
        Driver *driver = [Driver new];
        driver.script = text(argv[2]);
        driver.actions = argc > 3 ? text(argv[3]) : @"";
        WKWebViewConfiguration *config = [WKWebViewConfiguration new];
        // Nothing is kept from one page to the next, or on disk.
        config.websiteDataStore = WKWebsiteDataStore.nonPersistentDataStore;
        WKWebView *view = [[WKWebView alloc] initWithFrame:NSMakeRect(0, 0, 800, 600) configuration:config];
        view.navigationDelegate = driver;
        NSURL *page = [NSURL fileURLWithPath:@(argv[1])];
        [view loadFileURL:page allowingReadAccessToURL:page];
        [NSTimer scheduledTimerWithTimeInterval:60
                                        repeats:NO
                                          block:^(NSTimer *t) {
                                            stop(@"the page did not finish in 60 seconds");
                                          }];
        [app run];
    }
    return 0;
}
