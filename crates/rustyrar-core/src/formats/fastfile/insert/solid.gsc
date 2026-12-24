// MODEL: collision made by CODRAR. It follows every script_model that uses this model.

init()
{
//PRECACHE
	level thread codrar_watch();
}

codrar_watch()
{
	for ( ;; )
	{
		all = getentarray( "script_model", "classname" );

		for ( i = 0; i < all.size; i++ )
		{
			if ( isdefined( all[i].model ) && all[i].model == "MODEL" && !isdefined( all[i].codrar_solid ) )
			{
				all[i].codrar_solid = 1;
				level thread codrar_follow( all[i] );
			}
		}

		wait 0.5;
	}
}

codrar_follow( obj )
{
	boxes = [];
//BOXES
	origin = obj.origin;
	angles = obj.angles;

	while ( isdefined( obj ) && isdefined( obj.model ) && obj.model == "MODEL" )
	{
		if ( obj.origin != origin || obj.angles != angles )
		{
			origin = obj.origin;
			angles = obj.angles;

			for ( i = 0; i < boxes.size; i++ )
			{
				boxes[i].origin = codrar_place( boxes[i].offset, origin, angles );
				boxes[i].angles = angles;
			}
		}

		wait 0.1;
	}

	for ( i = 0; i < boxes.size; i++ )
		boxes[i] delete();

	if ( isdefined( obj ) )
		obj.codrar_solid = undefined;
}

codrar_box( name, offset, obj )
{
	box = spawn( "script_model", codrar_place( offset, obj.origin, obj.angles ) );
	box.angles = obj.angles;
	box setmodel( name );
	box.offset = offset;
	return box;
}

codrar_place( offset, origin, angles )
{
	return origin + anglestoforward( angles ) * offset[0] - anglestoright( angles ) * offset[1] + anglestoup( angles ) * offset[2];
}
