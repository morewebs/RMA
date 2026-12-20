#import <AuthenticationServices/AuthenticationServices.h>
#import <UIKit/UIKit.h>
#import <dispatch/dispatch.h>
#include <stdbool.h>

// On device, a release app's stderr need not reach the unified log.
void rma_log_sign_in_return(bool accepted) {
    NSLog(@"openremote: the sign-in came back to the app (%@)", accepted ? @"accepted" : @"refused");
}

@interface RMAWebAuthenticationContext : NSObject <ASWebAuthenticationPresentationContextProviding>
@property(nonatomic, strong) UIWindow *window;
@end

@implementation RMAWebAuthenticationContext
- (ASPresentationAnchor)presentationAnchorForWebAuthenticationSession:(ASWebAuthenticationSession *)session {
    (void)session;
    return self.window;
}
@end

// AuthenticationServices retains the started session on iOS 13+, but its
// presentation provider is weak. Keep one provider alive on the main queue.
static RMAWebAuthenticationContext *activeContext;

bool rma_start_web_authentication(void *view, const char *address, const char *callbackScheme,
                                  void (*returned)(const char *)) {
    UIView *webView = (__bridge UIView *)view;
    NSURL *url = [NSURL URLWithString:[NSString stringWithUTF8String:address]];
    NSString *scheme = [NSString stringWithUTF8String:callbackScheme];
    UIWindow *window = webView.window;
    if (activeContext || !url || !scheme || !window) {
        return false;
    }

    RMAWebAuthenticationContext *context = [RMAWebAuthenticationContext new];
    context.window = window;
    // The callback-object initializer requires iOS 17.4; RMA supports iOS 15.
    ASWebAuthenticationSession *session = [[ASWebAuthenticationSession alloc]
        initWithURL:url
        callbackURLScheme:scheme
        completionHandler:^(NSURL *callbackURL, NSError *error) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (activeContext != context) {
                    return;
                }
                activeContext = nil;
                if (!error && callbackURL) {
                    returned(callbackURL.absoluteString.UTF8String);
                } else if ([error.domain isEqualToString:ASWebAuthenticationSessionErrorDomain]
                           && error.code == ASWebAuthenticationSessionErrorCodeCanceledLogin) {
                    returned(NULL);
                }
            });
        }];
    session.presentationContextProvider = context;
    activeContext = context;
    if (![session start]) {
        activeContext = nil;
        return false;
    }
    return true;
}
