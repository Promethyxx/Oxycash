package io.github.promethyxx.oxycash

import android.app.job.JobParameters
import android.app.job.JobService
import android.content.Context

class NotifyJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        run(this, params.jobId)
        return false
    }

    override fun onStopJob(params: JobParameters): Boolean = false

    private companion object {
        init {
            System.loadLibrary("Oxycash_And")
        }

        @JvmStatic
        external fun run(context: Context, jobId: Int)
    }
}
