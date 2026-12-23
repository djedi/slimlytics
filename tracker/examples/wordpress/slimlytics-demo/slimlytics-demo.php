<?php
/**
 * Plugin Name: Slimlytics demo
 * Description: Example consent panel and optional custom event for the Slimlytics plugin.
 * Version:     1.0.0
 * License:     MIT
 * Update URI:  false
 */

defined( 'ABSPATH' ) || exit;

add_action(
	'wp_enqueue_scripts',
	static function (): void {
		// Depending on "slimlytics" runs this after the tracker, and not at all where it is not loaded.
		wp_enqueue_script(
			'slimlytics-demo',
			plugins_url( 'site.js', __FILE__ ),
			array( 'slimlytics' ),
			(string) filemtime( __DIR__ . '/site.js' ),
			array( 'strategy' => 'defer' )
		);
	}
);

// Optional custom event: only this name and plan are sent.
add_shortcode(
	'slimlytics_demo_signup',
	static function (): string {
		return '<button type="button" data-analytics-event="signup_click" data-analytics-plan="pro">Start trial</button>';
	}
);

add_action(
	'wp_footer',
	static function (): void {
		?>
		<aside id="analytics-consent" hidden>
			<div id="analytics-consent-form">
				<p>Allow cookieless, privacy-friendly analytics?</p>
				<button type="button" data-analytics-consent="granted">Allow</button>
				<button type="button" data-analytics-consent="denied">Decline</button>
			</div>
			<button type="button" id="analytics-consent-change">Change analytics choice</button>
		</aside>
		<?php
	}
);
