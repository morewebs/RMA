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
@property(nonatomic, copy) NSString *state;
@property(nonatomic, strong) dispatch_source_t timer;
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
                                  double remainingSeconds,
                                  void (*returned)(const char *), void (*cancelled)(const char *)) {
    // Match the daemon's elapsed time even when the user adjusts the clock.
    dispatch_time_t deadline = dispatch_time(DISPATCH_TIME_NOW, (int64_t)(remainingSeconds * NSEC_PER_SEC));
    UIView *webView = (__bridge UIView *)view;
    NSURL *url = [NSURL URLWithString:[NSString stringWithUTF8String:address]];
    NSString *scheme = [NSString stringWithUTF8String:callbackScheme];
    UIWindow *window = webView.window;
    if (activeContext || !url || !scheme || !window) {
        return false;
    }

    RMAWebAuthenticationContext *context = [RMAWebAuthenticationContext new];
    context.window = window;
    for (NSURLQueryItem *item in [NSURLComponents componentsWithURL:url resolvingAgainstBaseURL:NO].queryItems) {
        if ([item.name isEqualToString:@"state"]) {
            context.state = item.value;
            break;
        }
    }
    if (!context.state.length) {
        return false;
    }
    // The callback-object initializer requires iOS 17.4; RMA supports iOS 15.
    ASWebAuthenticationSession *session = [[ASWebAuthenticationSession alloc]
        initWithURL:url
        callbackURLScheme:scheme
        completionHandler:^(NSURL *callbackURL, NSError *error) {
            dispatch_async(dispatch_get_main_queue(), ^{
                if (activeContext != context) {
                    return;
                }
                dispatch_source_cancel(context.timer);
                activeContext = nil;
                if (!error && callbackURL) {
                    returned(callbackURL.absoluteString.UTF8String);
                } else if ([error.domain isEqualToString:ASWebAuthenticationSessionErrorDomain]
                           && error.code == ASWebAuthenticationSessionErrorCodeCanceledLogin) {
                    cancelled(context.state.UTF8String);
                }
            });
        }];
    session.presentationContextProvider = context;
    activeContext = context;
    if (![session start]) {
        activeContext = nil;
        return false;
    }
    // A sheet can outlive the original request. Do not retain a finished
    // session or let its timer dismiss a subsequent sign-in.
    __weak ASWebAuthenticationSession *weakSession = session;
    __weak RMAWebAuthenticationContext *weakContext = context;
    dispatch_source_t timer = dispatch_source_create(DISPATCH_SOURCE_TYPE_TIMER, 0, 0, dispatch_get_main_queue());
    context.timer = timer;
    dispatch_source_set_timer(timer, deadline, DISPATCH_TIME_FOREVER, 0);
    dispatch_source_set_event_handler(timer, ^{
        if (activeContext && activeContext == weakContext) {
            NSString *state = activeContext.state;
            dispatch_source_cancel(activeContext.timer);
            activeContext = nil;
            [weakSession cancel];
            cancelled(state.UTF8String);
        }
    });
    dispatch_activate(timer);
    return true;
}
