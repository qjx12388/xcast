#import <Foundation/Foundation.h>
#include "../../../crates/xcast-desktop/src/accessibility.m"
#include <mach/mach_time.h>
int main(void) { @autoreleasepool {
  mach_timebase_info_data_t tb; mach_timebase_info(&tb);
  for (int count=100; count<=10000; count*=10) {
    NSMutableArray *nodes=[NSMutableArray array];
    for(int i=0;i<count;i++) [nodes addObject:@{ @"id":[NSString stringWithFormat:@"item:%d",i], @"role":@"AXButton", @"label":@"Synthetic extension result", @"value":@"Synthetic subtitle. Accessory. Section", @"scene":@"12345678901234567890", @"press":@YES, @"selected":@NO, @"focused":@NO }];
    NSData *data=[NSJSONSerialization dataWithJSONObject:@{@"window":@"XCast",@"nodes":nodes,@"focus":@"input",@"status":@"",@"layout":@NO} options:0 error:nil];
    NSString *s=[[[NSString alloc] initWithData:data encoding:NSUTF8StringEncoding] autorelease];
    const char *json=s.UTF8String; xcast_ax_update(json);
    uint64_t t=mach_absolute_time(); int n=30;
    for (int i=0;i<n;i++) xcast_ax_update(json);
    double ms=(double)(mach_absolute_time()-t)*tb.numer/tb.denom/1e6/n;
    printf("nodes=%d bytes=%lu parse_ms_mean=%.3f samples=%d\n",count,(unsigned long)data.length,ms,n);
  }
} return 0; }
