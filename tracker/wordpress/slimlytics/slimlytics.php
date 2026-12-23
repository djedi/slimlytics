<?php
/**
 * Plugin Name:       Slimlytics
 * Plugin URI:        https://github.com/djedi/slimlytics/blob/main/docs/WORDPRESS.md
 * Description:       Cookieless, privacy-friendly analytics for a Slimlytics site.
 * Version:           1.0.0
 * Requires at least: 6.5
 * Requires PHP:      8.1
 * License:           MIT
 * Text Domain:       slimlytics
 * Update URI:        false
 *
 * `Update URI: false` stops WordPress from replacing this copy with a same-named directory plugin.
 */

namespace Slimlytics;

defined( 'ABSPATH' ) || exit;

const PLUGIN_FILE = __FILE__;

require __DIR__ . '/includes/config.php';
require __DIR__ . '/includes/frontend.php';
require __DIR__ . '/includes/settings.php';
require __DIR__ . '/includes/diagnostics.php';

// Registered on every request, so WP-CLI and other code saving the option is validated too.
add_action( 'init', __NAMESPACE__ . '\register_option' );

add_action( 'wp_head', __NAMESPACE__ . '\print_settings', 1 );
add_action( 'wp_enqueue_scripts', __NAMESPACE__ . '\enqueue_tracker' );

add_action( 'admin_menu', __NAMESPACE__ . '\add_settings_page' );
add_action( 'admin_init', __NAMESPACE__ . '\add_settings_form' );
add_filter( 'plugin_action_links_' . plugin_basename( __FILE__ ), __NAMESPACE__ . '\add_settings_link' );
add_filter( 'site_status_tests', __NAMESPACE__ . '\add_site_health_test' );

// Declares support to the WP Consent API plugin; assets/slimlytics.js follows its "statistics" choice.
add_filter( 'wp_consent_api_registered_' . plugin_basename( __FILE__ ), '__return_true' );
