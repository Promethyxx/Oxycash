package io.github.promethyxx.oxycash;

import android.app.job.JobParameters;
import android.app.job.JobService;
import android.content.Context;

public class NotifyJob extends JobService {
    static {
        System.loadLibrary("Oxycash_And");
    }

    private static native void run(Context context, int jobId);

    @Override
    public boolean onStartJob(JobParameters params) {
        run(this, params.getJobId());
        return false;
    }

    @Override
    public boolean onStopJob(JobParameters params) {
        return false;
    }
}
