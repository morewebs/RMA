#import <SafariServices/SafariServices.h>
#import <UIKit/UIKit.h>
#include <stdbool.h>

// Shows a page over the app. Safari itself would put the app to sleep, and
// with it the in-app daemon that carries the page from the user's machine.
bool rma_show_page(void *view, const char *address) {
    UIView *webView = (__bridge UIView *)view;
    NSURL *url = [NSURL URLWithString:[NSString stringWithUTF8String:address]];
    UIViewController *top = webView.window.rootViewController;
    // SFSafariViewController throws for any other scheme.
    NSString *scheme = url.scheme.lowercaseString;
    if (!top || !([scheme isEqualToString:@"http"] || [scheme isEqualToString:@"https"])) {
        return false;
    }
    while (top.presentedViewController && !top.presentedViewController.isBeingDismissed) {
        top = top.presentedViewController;
    }
    SFSafariViewController *page = [[SFSafariViewController alloc] initWithURL:url];
    page.dismissButtonStyle = SFSafariViewControllerDismissButtonStyleClose;
    [top presentViewController:page animated:YES completion:nil];
    return true;
}
