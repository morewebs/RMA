#import <AuthenticationServices/AuthenticationServices.h>
#import <UIKit/UIKit.h>
#import <dispatch/dispatch.h>
#include <stdbool.h>

// Tao 0.37 delivers openURLContexts on an existing scene but drops the
// connection options on the first one. Keep its delegate and take the
// launch URLs once, when the Rust handler is ready on the main thread.
static NSSet<UIOpenURLContext *> *launchURLs;

@interface RMAWindowScene : UIWindowScene
@end

@implementation RMAWindowScene
- (instancetype)initWithSession:(UISceneSession *)session
              connectionOptions:(UISceneConnectionOptions *)options {
    self = [super initWithSession:session connectionOptions:options];
    if (self) {
        launchURLs = options.URLContexts;
    }
    return self;
}
@end

void rma_take_launch_urls(void (*returned)(const char *)) {
    NSSet<UIOpenURLContext *> *urls = launchURLs;
    launchURLs = nil;
    for (UIOpenURLContext *context in urls) {
        returned(context.URL.absoluteString.UTF8String);
    }
}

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
