<?php
/** Deleting the plugin removes its only stored data. Deactivating it keeps the settings. */

defined( 'WP_UNINSTALL_PLUGIN' ) || exit;

if ( is_multisite() ) {
	foreach ( get_sites( array( 'fields' => 'ids', 'number' => 0 ) ) as $slimlytics_site ) {
		delete_blog_option( $slimlytics_site, 'slimlytics' );
	}
} else {
	delete_option( 'slimlytics' );
}
